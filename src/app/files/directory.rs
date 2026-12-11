use anyhow::{Context, Result, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError},
    protocol::{FileType, SftpString, StatusCode},
};

pub(super) struct Entry {
    pub name: SftpString,
    pub kind: FileType,
    pub size: Option<u64>,
}

impl Entry {
    pub fn can_open(&self) -> bool {
        self.kind.is_dir() || self.kind.is_file()
    }
}

pub(super) enum Target {
    Directory(SftpString),
    Address(SftpString),
}

pub(super) fn input_path(directory: &SftpString, input: &str) -> SftpString {
    if input == "~" {
        ".".into()
    } else if let Some(relative) = input.strip_prefix("~/") {
        SftpString::from(".").join(relative)
    } else if input.starts_with('/') {
        input.into()
    } else {
        directory.join(input)
    }
}

pub(super) fn file_index(entries: &[Entry], name: &[u8]) -> Option<usize> {
    let index = entries
        .binary_search_by(|entry| {
            if entry.kind.is_dir() {
                std::cmp::Ordering::Less
            } else {
                entry.name.as_bytes().cmp(name)
            }
        })
        .ok()?;
    entries[index].kind.is_file().then_some(index)
}

pub(super) fn split_parent(path: &SftpString) -> (SftpString, &[u8]) {
    let bytes = path.as_bytes();
    let bytes = bytes
        .strip_suffix(b"/")
        .filter(|p| !p.is_empty())
        .unwrap_or(bytes);
    match bytes.iter().rposition(|&b| b == b'/') {
        Some(i) => (SftpString::from(&bytes[..i.max(1)]), &bytes[i + 1..]),
        None => ("..".into(), bytes),
    }
}

pub(super) struct Directory {
    pub path: SftpString,
    pub entries: Vec<Entry>,
    pub file: Option<usize>,
}

pub(super) fn read_error(error: &anyhow::Error) -> String {
    if let Some(SftpError::Status(status)) = error.downcast_ref() {
        match status.status_code {
            StatusCode::NoSuchFile => return "路径不存在".into(),
            StatusCode::PermissionDenied => return "没有权限读取此路径".into(),
            _ => {}
        }
    }
    format!("读取目录失败 · {error:#}")
}

impl Directory {
    pub async fn read(sftp: &SftpSession, target: Target) -> Result<Self> {
        let (path, file) = match target {
            Target::Directory(path) => (sftp.canonicalize(path).await?, None),
            Target::Address(path) => {
                let path = sftp.canonicalize(path).await?;
                let kind = sftp.metadata(&path).await?.file_type();
                if kind.is_dir() {
                    (path, None)
                } else {
                    ensure!(kind.is_file(), "该路径不是目录或普通文件");
                    let (parent, file) = split_parent(&path);
                    (parent, Some(SftpString::from(file)))
                }
            }
        };
        let mut entries: Vec<_> = sftp
            .read_dir(&path)
            .await?
            .map(|e| Entry {
                name: e.file_name(),
                kind: e.file_type(),
                size: e.metadata().size,
            })
            .collect();
        entries.sort_by(|a, b| {
            b.kind
                .is_dir()
                .cmp(&a.kind.is_dir())
                .then_with(|| a.name.cmp(&b.name))
        });
        let file = file
            .map(|name| file_index(&entries, name.as_bytes()).context("文件已移走，请重新定位"))
            .transpose()?;
        Ok(Self {
            path,
            entries,
            file,
        })
    }
}
