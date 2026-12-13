use std::{borrow::Cow, sync::Arc};

use super::sort::{Key, Order};

use anyhow::{Context, Result, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError, fs::ReadDir},
    protocol::{FileType, SftpString, StatusCode},
};

#[derive(Clone, Debug)]
pub(super) struct RemoteItem {
    pub name: SftpString,
    pub size: Option<u64>,
    pub is_dir: bool,
}

// Let an in-flight request close its SFTP directory handle even if the
// transfer stops waiting. Only this one listing can outlive cancellation.
pub(super) async fn transfer_entries(sftp: &Arc<SftpSession>, path: SftpString) -> Result<ReadDir> {
    let session = sftp.clone();
    tokio::spawn(async move { session.read_dir(path).await })
        .await?
        .context("无法读取远端文件夹")
}

pub(super) struct Entry {
    pub name: SftpString,
    pub kind: FileType,
    pub size: Option<u64>,
    pub modified: Option<u64>,
}

impl Entry {
    pub fn key(&self) -> Key<'_> {
        Key {
            name: self.name.as_bytes(),
            directory: self.kind.is_dir(),
            size: self.size.filter(|_| self.kind.is_file()),
            modified: self.modified,
        }
    }

    pub fn can_open(&self) -> bool {
        !self.kind.is_other()
    }
}

pub(super) fn display_path(path: &SftpString) -> Cow<'_, str> {
    display_bytes(path.as_bytes())
}

pub(super) fn display_bytes(bytes: &[u8]) -> Cow<'_, str> {
    let value = String::from_utf8_lossy(bytes);
    if !value.contains(char::is_control) {
        return value;
    }
    let mut line = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_control() {
            line.extend(ch.escape_default());
        } else {
            line.push(ch);
        }
    }
    Cow::Owned(line)
}

pub(super) enum Target {
    Directory(SftpString),
    Address(SftpString),
    OpenLink(SftpString),
}

pub(super) enum Resolved {
    Directory(Directory),
    Download {
        path: SftpString,
        name: SftpString,
        size: Option<u64>,
    },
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
    entries
        .iter()
        .position(|entry| entry.kind.is_file() && entry.name.as_bytes() == name)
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

pub(super) fn child_toward<'a>(directory: &[u8], previous: &'a [u8]) -> Option<&'a [u8]> {
    let prefix = directory.strip_suffix(b"/").unwrap_or(directory);
    let rest = previous.strip_prefix(prefix)?.strip_prefix(b"/")?;
    rest.split(|&b| b == b'/')
        .next()
        .filter(|name| !name.is_empty())
}

pub(super) struct Directory {
    pub path: SftpString,
    pub entries: Vec<Entry>,
    pub file: Option<usize>,
}

pub(super) fn read_error(error: &anyhow::Error, opening_link: bool) -> String {
    match error.downcast_ref::<SftpError>() {
        Some(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
            if opening_link {
                "链接目标不存在"
            } else {
                "路径不存在"
            }
            .into()
        }
        Some(SftpError::Status(status)) if status.status_code == StatusCode::PermissionDenied => {
            "没有权限读取此路径".into()
        }
        Some(_) => format!("无法读取远端路径 · {error:#}"),
        None => format!("{error:#}"),
    }
}

impl Target {
    pub async fn resolve(self, sftp: &SftpSession, order: Order) -> Result<Resolved> {
        let opening_link = matches!(self, Self::OpenLink(_));
        let (path, file) = match self {
            Self::Directory(path) => (sftp.canonicalize(path).await?, None),
            Self::Address(requested) | Self::OpenLink(requested) => {
                let path = sftp.canonicalize(&requested).await?;
                let metadata = sftp.metadata(&path).await?;
                let kind = metadata.file_type();
                if kind.is_dir() {
                    (path, None)
                } else {
                    ensure!(kind.is_file(), "目标不是目录或普通文件");
                    if opening_link {
                        let (_, name) = split_parent(&requested);
                        return Ok(Resolved::Download {
                            path,
                            name: name.into(),
                            size: metadata.size,
                        });
                    }
                    let (parent, file) = split_parent(&path);
                    (parent, Some(SftpString::from(file)))
                }
            }
        };
        let mut directory = Directory::read(sftp, path, order).await?;
        if let Some(name) = file {
            let index = file_index(&directory.entries, name.as_bytes())
                .context("文件已移走，请重新定位")?;
            directory.file = Some(index);
        }
        Ok(Resolved::Directory(directory))
    }
}

impl Directory {
    pub async fn read(sftp: &SftpSession, path: SftpString, order: Order) -> Result<Self> {
        // Convert SFTP v3 Unix seconds to the same 100 ns FILETIME ticks as local entries.
        const UNIX_EPOCH: u64 = 116_444_736_000_000_000;
        let mut entries: Vec<_> = sftp
            .read_dir(&path)
            .await?
            .map(|e| {
                let meta = e.metadata();
                Entry {
                    name: e.file_name(),
                    kind: meta.file_type(),
                    size: meta.size,
                    modified: meta.mtime.map(|t| UNIX_EPOCH + u64::from(t) * 10_000_000),
                }
            })
            .collect();
        order.apply(&mut entries, Entry::key);
        Ok(Self {
            path,
            entries,
            file: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, FileType, Order, file_index};
    use crate::app::files::sort::Column;

    #[test]
    fn reordering_keeps_exact_names_and_places_unknown_sizes_after_empty_files() {
        let item = |name: &[u8], kind, size| Entry {
            name: name.into(),
            kind,
            size,
            modified: None,
        };
        let mut entries = [
            item(b"logs", FileType::Dir, Some(4096)),
            item(b"a", FileType::File, None),
            item(b"b", FileType::File, Some(0)),
            item(b"log-\xfe", FileType::File, Some(12)),
            item(b"log-\xff", FileType::File, Some(31)),
        ];
        let mut order = Order::default();
        let selected = order.reorder(Column::Size, &mut entries, Entry::key, Some(4));
        assert_eq!(selected, Some(1));
        assert_eq!(file_index(&entries, b"log-\xff"), selected);
        assert_eq!(file_index(&entries, b"b"), Some(3));
        let selected = order.reorder(Column::Size, &mut entries, Entry::key, selected);
        assert_eq!(selected, Some(3));
        assert_eq!(file_index(&entries, b"log-\xff"), selected);
        assert_eq!(file_index(&entries, b"b"), Some(1));
        assert_eq!(file_index(&entries, b"a"), Some(4));
    }
}
