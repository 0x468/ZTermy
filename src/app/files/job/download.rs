use std::{
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use russh_sftp::protocol::SftpString;

use super::{Item, RemoteItem};

pub(super) enum Download {
    Single {
        remote: SftpString,
        local: PathBuf,
        size: Option<u64>,
    },
    Selection {
        parent: SftpString,
        directory: PathBuf,
        files: Vec<RemoteItem>,
    },
}

impl Download {
    pub fn selection(
        parent: SftpString,
        directory: PathBuf,
        items: Vec<RemoteItem>,
    ) -> Result<Self, RemoteItem> {
        // Validate the entire selection before starting. Keep long directory
        // prefixes once and join the current component only when needed.
        if let Some(invalid) = items
            .iter()
            .find(|item| windows_file_name(&item.name).is_none())
        {
            return Err(invalid.clone());
        }
        Ok(Self::Selection {
            parent,
            directory,
            files: items,
        })
    }

    pub fn directory(&self) -> Option<&Path> {
        match self {
            Self::Single { local, .. } => local.parent(),
            Self::Selection { directory, .. } => Some(directory),
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Single { .. } => 1,
            Self::Selection { files, .. } => files.len(),
        }
    }

    pub fn item(&self, index: usize, action: String) -> Item {
        match self {
            Self::Single {
                local,
                remote,
                size,
            } => Item {
                local: local.clone(),
                remote: remote.clone(),
                action,
                size: *size,
                is_dir: false,
            },
            Self::Selection {
                parent,
                directory,
                files,
            } => {
                let item = &files[index];
                Item {
                    local: directory.join(item.name.to_str().unwrap()),
                    remote: parent.join(&item.name),
                    action,
                    size: item.size,
                    is_dir: item.is_dir,
                }
            }
        }
    }
}

pub(super) async fn exists(local: &Path) -> Result<bool> {
    match tokio::fs::symlink_metadata(local).await {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).context("无法检查本机文件"),
    }
}

// A server-supplied name must describe exactly one ordinary Windows file.
pub(in crate::app::files) fn windows_file_name(remote: &SftpString) -> Option<&str> {
    let name = remote.to_str().ok()?;
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        || name.contains(char::is_control)
        || name.encode_utf16().count() > 255
    {
        return None;
    }
    let stem = name
        .split('.')
        .next()?
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    (!device).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::{Download, Path, RemoteItem, SftpString, windows_file_name};

    #[test]
    fn invalid_later_name_never_returns_a_partial_download_plan() {
        let parent = SftpString::from(&b"/raw-\xff"[..]);
        let directory = Path::new(r"D:\out");
        let first = RemoteItem {
            name: "清单.txt".into(),
            size: Some(9),
            is_dir: false,
        };
        let invalid = RemoteItem {
            name: "a:stream".into(),
            size: None,
            is_dir: true,
        };
        assert!(matches!(
            Download::selection(parent.clone(), directory.to_owned(), vec![first.clone(), invalid]),
            Err(item) if item.name.as_bytes() == b"a:stream"
        ));
        let valid = RemoteItem {
            name: "资源".into(),
            size: None,
            is_dir: true,
        };
        let files = Download::selection(parent, directory.to_owned(), vec![first, valid]).unwrap();
        assert_eq!(
            files.item(0, String::new()).local,
            directory.join("清单.txt")
        );
        assert_eq!(
            files.item(1, String::new()).remote.as_bytes(),
            [b"/raw-\xff/".as_slice(), "资源".as_bytes()].concat()
        );
        assert!(files.item(1, String::new()).is_dir);
    }

    #[test]
    fn direct_download_never_interprets_remote_names_as_windows_paths_or_devices() {
        for name in [
            r"..\outside",
            "/root",
            r"C:\x",
            "x:stream",
            "name.",
            "name ",
            "..",
            "report\n1",
            "nUl.txt",
            "aux .txt",
            "cOm1",
            "LPT².log",
            "CONOUT$",
        ] {
            assert!(windows_file_name(&name.into()).is_none(), "{name}");
        }
        assert!(windows_file_name(&b"\xff".as_slice().into()).is_none());
        assert!(windows_file_name(&"🌲".repeat(128).into()).is_none());
        for name in ["普通文件.txt", ".env", "COM10.txt", "auxiliary"] {
            assert_eq!(windows_file_name(&name.into()), Some(name));
        }
    }
}
