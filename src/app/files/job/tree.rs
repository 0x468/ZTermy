use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError, fs::ReadDir},
    protocol::SftpString,
};
use tokio::{
    fs,
    sync::{oneshot, watch},
};
use ztermy::ssh::transfer;

use super::super::directory::display_path;
use super::{Transferred, download, name_taken, upload, windows_file_name};

#[derive(Default)]
pub(super) struct Counts {
    pub files: usize,
    pub created: usize,
    pub skipped: usize,
    pub ignored: usize,
    pub has_folder: bool,
}

impl Counts {
    pub fn folder() -> Self {
        Self {
            has_folder: true,
            ..Self::default()
        }
    }

    pub fn merge(&mut self, folder: &Self) {
        self.has_folder = true;
        self.files += folder.files;
        self.created += folder.created;
        self.skipped += folder.skipped;
        self.ignored += folder.ignored;
    }

    pub fn summary(&self, verb: &str, finished: bool) -> String {
        let mut message = format!("已{verb} {}", self.files);
        if self.has_folder || finished && self.skipped == 0 && self.ignored == 0 {
            message.push_str(" 个文件");
        }
        for (label, count) in [
            ("新建文件夹", self.created),
            ("跳过同名", self.skipped),
            ("跳过链接或特殊文件", self.ignored),
        ] {
            if count > 0 {
                message.push_str(&format!(" · {label} {count}"));
            }
        }
        message
    }
}

#[derive(Clone, Copy)]
pub(super) enum Direction {
    Upload,
    Download,
}

struct Paths {
    local: PathBuf,
    remote: SftpString,
}

struct Frame {
    paths: Paths,
    source: Source,
    merge: bool,
}

enum Source {
    Local(Box<fs::ReadDir>),
    Remote(ReadDir),
}

enum Child {
    Ignore,
    File(String),
    Directory(String),
}

impl Source {
    async fn next(&mut self) -> Result<Option<Child>> {
        let (name, folder) = match self {
            Self::Local(reader) => {
                let Some(entry) = reader.next_entry().await? else {
                    return Ok(None);
                };
                let kind = entry.file_type().await?;
                if !kind.is_dir() && !kind.is_file() {
                    return Ok(Some(Child::Ignore));
                }
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("文件名无法转换为 UTF-8"))?;
                (name, kind.is_dir())
            }
            Self::Remote(reader) => {
                let Some(entry) = reader.next() else {
                    return Ok(None);
                };
                let kind = entry.file_type();
                if !kind.is_dir() && !kind.is_file() {
                    return Ok(Some(Child::Ignore));
                }
                let raw = entry.file_name();
                let name = windows_file_name(&raw)
                    .with_context(|| format!("“{}”无法在 Windows 中保存", display_path(&raw)))?;
                (name.to_owned(), kind.is_dir())
            }
        };
        Ok(Some(if folder {
            Child::Directory(name)
        } else {
            Child::File(name)
        }))
    }
}

enum Destination {
    New,
    Merge,
    Conflict,
}

async fn local_folder(path: &Path) -> Result<Destination> {
    match fs::create_dir(path).await {
        Ok(()) => Ok(Destination::New),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            Ok(if fs::symlink_metadata(path).await?.is_dir() {
                Destination::Merge
            } else {
                Destination::Conflict
            })
        }
        Err(err) => Err(err).context("无法创建本机文件夹"),
    }
}

async fn remote_folder(sftp: &SftpSession, path: &SftpString) -> Result<Destination> {
    match sftp.create_dir(path).await {
        Ok(()) => Ok(Destination::New),
        Err(SftpError::Status(status)) => match sftp.symlink_metadata(path).await {
            Ok(meta) if meta.is_dir() => Ok(Destination::Merge),
            Ok(_) => Ok(Destination::Conflict),
            Err(_) => Err(SftpError::Status(status)).context("无法创建远端文件夹"),
        },
        Err(err) => Err(err).context("无法创建远端文件夹"),
    }
}

impl Direction {
    async fn enter(
        self,
        sftp: &Arc<SftpSession>,
        paths: Paths,
        counts: &mut Counts,
        cancel: &mut oneshot::Receiver<()>,
    ) -> Result<Option<Frame>> {
        let (source, destination) = match self {
            Self::Upload => {
                let source = fs::read_dir(&paths.local)
                    .await
                    .context("无法读取本机文件夹")?;
                // A sent MKDIR may succeed even if the user stops waiting for its reply.
                let destination = tokio::select! {
                    biased;
                    _ = cancel => bail!("传输已取消，请刷新核对远端目录"),
                    result = remote_folder(sftp, &paths.remote) => result?,
                };
                (Source::Local(Box::new(source)), destination)
            }
            Self::Download => {
                // Dropping read_dir midway would abandon its remote directory handle.
                // Let it finish closing, but stop before creating the local directory.
                let session = sftp.clone();
                let remote = paths.remote.clone();
                let read = tokio::spawn(async move { session.read_dir(remote).await });
                let source = tokio::select! {
                    biased;
                    _ = cancel => bail!("传输已取消"),
                    result = read => result?.context("无法读取远端文件夹")?,
                };
                (Source::Remote(source), local_folder(&paths.local).await?)
            }
        };
        let merge = match destination {
            Destination::New => {
                counts.created += 1;
                false
            }
            Destination::Merge => true,
            Destination::Conflict => {
                counts.skipped += 1;
                return Ok(None);
            }
        };
        Ok(Some(Frame {
            paths,
            source,
            merge,
        }))
    }

    async fn exists(self, sftp: &SftpSession, paths: &Paths) -> Result<bool> {
        match self {
            Self::Download => download::exists(&paths.local).await,
            Self::Upload => upload::exists(sftp, &paths.remote).await,
        }
    }
}

// Keep just the open ancestry. SFTP closes its directory handle before
// returning the iterator, and each file owns its own staging/commit step.
pub(super) async fn copy(
    direction: Direction,
    sftp: &Arc<SftpSession>,
    local: PathBuf,
    remote: SftpString,
    mut cancel: oneshot::Receiver<()>,
    report: watch::Sender<Transferred>,
    counts: &mut Counts,
) -> Result<()> {
    let root = Paths { local, remote };
    if matches!(direction, Direction::Download) {
        // A previously selected directory can have become a link since listing.
        let attrs = tokio::select! {
            biased;
            _ = &mut cancel => bail!("传输已取消"),
            attrs = sftp.symlink_metadata(&root.remote) => attrs?,
        };
        if !attrs.is_dir() {
            bail!("远端文件夹已变化，请刷新后重试");
        }
    }
    let Some(first) = direction.enter(sftp, root, counts, &mut cancel).await? else {
        return Ok(());
    };
    let mut stack = vec![first];
    let mut total = 0;
    let mut last = Instant::now();
    report.send_replace(Transferred::folder(0, 0));
    while let Some(frame) = stack.last_mut() {
        let next = tokio::select! {
            biased;
            _ = &mut cancel => bail!("传输已取消"),
            entry = frame.source.next() => entry?,
        };
        let Some(child) = next else {
            stack.pop();
            continue;
        };
        let name = match &child {
            Child::Directory(name) | Child::File(name) => name,
            Child::Ignore => {
                counts.ignored += 1;
                continue;
            }
        };
        let paths = Paths {
            local: frame.paths.local.join(name),
            remote: frame.paths.remote.join(name.as_str()),
        };
        if matches!(child, Child::Directory(_)) {
            if let Some(dir) = direction
                .enter(sftp, paths, counts, &mut cancel)
                .await
                .with_context(|| name.clone())?
            {
                stack.push(dir);
            }
            continue;
        }
        if frame.merge {
            let exists = tokio::select! {
                biased;
                _ = &mut cancel => bail!("传输已取消"),
                check = direction.exists(sftp, &paths) => check?,
            };
            if exists {
                counts.skipped += 1;
                continue;
            }
        }
        let progress = |copied| {
            if last.elapsed() >= Duration::from_millis(100) {
                report.send_replace(Transferred::folder(total + copied, counts.files));
                last = Instant::now();
            }
        };
        let result = match direction {
            Direction::Upload => {
                transfer::upload(sftp, &paths.local, paths.remote, &mut cancel, progress).await
            }
            Direction::Download => {
                transfer::download(sftp, paths.remote, &paths.local, &mut cancel, progress).await
            }
        };
        match result {
            Ok(bytes) => {
                total += bytes;
                counts.files += 1;
            }
            Err(err) if name_taken(&err) => counts.skipped += 1,
            Err(err) => return Err(err).context(name.clone()),
        }
    }
    Ok(())
}
