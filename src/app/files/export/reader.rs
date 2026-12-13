use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use russh_sftp::{
    client::{SftpSession, fs::File},
    protocol::SftpString,
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt},
    runtime::Handle,
    sync::watch,
};
use virtual_file_transfer::{FileSource, SourceReader, VirtualFile};
use ztermy::ssh::transfer::download_size;

use super::manifest::Summary;

#[derive(Default)]
pub(super) struct Activity {
    pub bytes: AtomicU64,
    pub opened: AtomicBool,
    pub error: OnceLock<&'static str>,
    pub summary: OnceLock<Summary>,
}

#[derive(Clone)]
pub(super) struct Channel {
    pub runtime: Handle,
    pub sftp: Arc<SftpSession>,
    pub stop: watch::Receiver<()>,
    pub activity: Arc<Activity>,
}

struct Source {
    channel: Arc<Channel>,
    path: SftpString,
    size: Option<u64>,
    high_water: Arc<AtomicU64>,
}

impl Channel {
    pub fn offer(
        self: &Arc<Self>,
        name: &str,
        path: SftpString,
        size: Option<u64>,
    ) -> virtual_file_transfer::Result<VirtualFile> {
        let source = Source {
            channel: self.clone(),
            path,
            size,
            high_water: Arc::default(),
        };
        let file = VirtualFile::new(name, Box::new(source))?;
        Ok(match size {
            Some(n) => file.with_size(n),
            None => file,
        })
    }

    // Only the OLE apartment waits for the network. Closing the owning view interrupts a read.
    fn wait<T>(&mut self, operation: impl Future<Output = io::Result<T>>) -> io::Result<T> {
        self.runtime.block_on(async {
            tokio::select! {
                biased;
                Ok(()) = self.stop.changed() => Err(io::ErrorKind::Interrupted.into()),
                result = operation => result,
            }
        })
    }
}

impl FileSource for Source {
    fn open(&self) -> io::Result<SourceReader> {
        self.channel.activity.opened.store(true, Ordering::Relaxed);
        let mut channel = self.channel.as_ref().clone();
        let file = channel
            .wait(async {
                let file = self
                    .channel
                    .sftp
                    .open(self.path.clone())
                    .await
                    .map_err(io::Error::other)?;
                if let Some(expected) = self.size
                    && let Some(actual) = download_size(&file).await.map_err(io::Error::other)?
                    && actual != expected
                {
                    let _ = self
                        .channel
                        .activity
                        .error
                        .set("远端文件已变化，请刷新后重试");
                    return Err(io::Error::other("远端文件大小已变化"));
                }
                Ok(file)
            })
            .inspect_err(|_| {
                let _ = channel.activity.error.set("无法打开远端文件");
            })?;
        Ok(SourceReader::seekable(Reader {
            channel,
            file,
            position: 0,
            size: self.size,
            high_water: self.high_water.clone(),
        }))
    }
}

struct Reader {
    channel: Channel,
    file: File,
    position: u64,
    size: Option<u64>,
    high_water: Arc<AtomicU64>,
}

impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = self.size.map_or(buffer.len(), |n| {
            buffer.len().min(n.saturating_sub(self.position) as usize)
        });
        if length == 0 {
            return Ok(0);
        }
        let n = self
            .channel
            .wait(async {
                let n = self.file.read(&mut buffer[..length]).await?;
                if n == 0 && self.size.is_some() {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                Ok(n)
            })
            .inspect_err(|_| {
                let _ = self.channel.activity.error.set("读取远端文件失败");
            })?;
        self.position += n as u64;
        // The shell may reopen a stream or seek back to its beginning.
        let previous = self.high_water.fetch_max(self.position, Ordering::Relaxed);
        if self.position > previous {
            self.channel
                .activity
                .bytes
                .fetch_add(self.position - previous, Ordering::Relaxed);
        }
        Ok(n)
    }
}

impl Seek for Reader {
    fn seek(&mut self, offset: SeekFrom) -> io::Result<u64> {
        if offset != SeekFrom::Current(0) {
            self.position = self.channel.wait(self.file.seek(offset))?;
        }
        Ok(self.position)
    }
}
