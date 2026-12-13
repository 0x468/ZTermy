use std::sync::{Arc, atomic::Ordering};

use russh_sftp::protocol::SftpString;
use virtual_file_transfer::{VirtualFile, windows::FileGroup};

use super::{RemoteItem, reader::Channel};
use crate::app::files::{directory::transfer_entries, job::windows_file_name};

pub(super) struct Summary {
    pub total: Option<u64>,
    pub ignored: usize,
}

impl Channel {
    pub fn manifest(
        self: Arc<Self>,
        base: SftpString,
        roots: Vec<RemoteItem>,
    ) -> Option<FileGroup> {
        let mut stop = self.stop.clone();
        self.runtime.block_on(async {
            tokio::select! {
                biased;
                _ = stop.changed() => None,
                result = self.collect(base, roots) => match result {
                    Ok((group, summary)) => {
                        let _ = self.activity.summary.set(summary);
                        Some(group)
                    }
                    Err(reason) => {
                        let _ = self.activity.error.set(reason);
                        None
                    }
                }
            }
        })
    }

    async fn collect(
        self: &Arc<Self>,
        base: SftpString,
        roots: Vec<RemoteItem>,
    ) -> Result<(FileGroup, Summary), &'static str> {
        let mut total = Some(0u64);
        let mut ignored = 0;
        let mut descriptor = |prefix: &str, item: RemoteItem| {
            let name = windows_file_name(&item.name).ok_or("文件名不适用于 Windows，请先重命名")?;
            let relative = format!("{prefix}{name}");
            if item.is_dir {
                VirtualFile::directory(&relative)
            } else {
                total = total.and_then(|bytes| bytes.checked_add(item.size?));
                self.offer(&relative, base.join(relative.as_str()), item.size)
            }
            .map_err(|_| "相对路径过长，请分层下载")
        };

        // The descriptor list doubles as a queue. Parents always precede children
        // and each directory listing can be released before the next request.
        let root_count = roots.len();
        let mut files = roots
            .into_iter()
            .map(|item| descriptor("", item))
            .collect::<Result<Vec<_>, _>>()?;
        let mut cursor = 0;
        while cursor < files.len() {
            let entry = &files[cursor];
            cursor += 1;
            if !entry.is_directory() {
                continue;
            }
            self.activity.opened.store(true, Ordering::Relaxed);
            let remote = base.join(entry.name());
            if cursor <= root_count {
                let attrs = self
                    .sftp
                    .symlink_metadata(&remote)
                    .await
                    .map_err(|_| "无法读取远端文件夹")?;
                if !attrs.is_dir() {
                    return Err("远端文件夹已变化，请刷新后重试");
                }
            }
            let prefix = format!("{}/", entry.name());
            let children = transfer_entries(&self.sftp, remote)
                .await
                .map_err(|_| "无法读取远端文件夹")?;
            for child in children {
                let attrs = child.metadata();
                let kind = attrs.file_type();
                if !kind.is_file() && !kind.is_dir() {
                    ignored += 1;
                    continue;
                }
                let item = RemoteItem {
                    name: child.file_name(),
                    size: attrs.size,
                    is_dir: kind.is_dir(),
                };
                files.push(descriptor(&prefix, item)?);
            }
        }
        let group = FileGroup::new(files).map_err(|_| "Windows 路径重名，请先重命名")?;
        Ok((group, Summary { total, ignored }))
    }
}
