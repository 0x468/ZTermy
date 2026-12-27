use std::{
    env,
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use bytes::Bytes;
use conpty_oxide::{
    ConPtyBackend, SessionOptions, Size,
    tokio::{Command as PtyCommand, OwnedReadHalf, Session},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    runtime::Handle,
    sync::mpsc,
};
use ztermy::terminal::GridSize;

use super::transport::{Channels, Command, OUTPUT_CAPACITY, Output};

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::app) enum Shell {
    #[serde(rename = "powershell")]
    Pwsh,
    Cmd,
    Wsl,
}

impl Shell {
    pub(in crate::app) fn name(self) -> &'static str {
        match self {
            Self::Pwsh => "PowerShell",
            Self::Cmd => "命令提示符",
            Self::Wsl => "WSL",
        }
    }

    fn command(self) -> Result<PtyCommand> {
        let system = PathBuf::from(env::var_os("SystemRoot").context("找不到 Windows 系统目录")?)
            .join("System32");
        let executable = match self {
            Self::Pwsh => env::var_os("PATH")
                .and_then(|paths| {
                    env::split_paths(&paths)
                        .filter(|path| path.is_absolute())
                        .map(|path| path.join("pwsh.exe"))
                        .find(|path| path.is_file())
                })
                .unwrap_or_else(|| system.join(r"WindowsPowerShell\v1.0\powershell.exe")),
            Self::Cmd => system.join("cmd.exe"),
            Self::Wsl => system.join("wsl.exe"),
        };
        let mut command = PtyCommand::new(executable);
        command.env("TERM", ztermy::terminal::TERM_TYPE);
        command.current_dir(env::home_dir().context("找不到 Windows 用户目录")?);
        if self == Self::Wsl {
            command.args(["--cd", "~"]);
        }
        if env::var_os("ZTERMY_TEST_ISOLATED_SHELLS").as_deref() == Some("1".as_ref()) {
            match self {
                Self::Pwsh => command.args([
                    "-NoProfile", "-NoExit", "-Command",
                    concat!(
                        "if (Get-Command Set-PSReadLineOption -ErrorAction Ignore) { ",
                        "Set-PSReadLineOption -HistorySaveStyle SaveNothing -HistorySavePath ",
                        "([IO.Path]::Combine([IO.Path]::GetTempPath(), [guid]::NewGuid().ToString())) }"
                    ),
                ]),
                Self::Cmd => command.arg("/D"),
                Self::Wsl => command.args(["--exec", "/bin/sh", "-i"]),
            };
        }
        Ok(command)
    }
}

pub(super) fn start(shell: Shell, runtime: &Handle, size: GridSize) -> Channels {
    let (send, input) = mpsc::unbounded_channel();
    let (output, receive) = mpsc::channel(OUTPUT_CAPACITY);
    runtime.spawn(async move {
        let run = async {
            let session = tokio::task::spawn_blocking(move || {
                #[cfg(feature = "bundled-conpty")]
                let backend = ConPtyBackend::auto()?;
                #[cfg(not(feature = "bundled-conpty"))]
                let backend = ConPtyBackend::system()?;
                let options = SessionOptions::new()
                    .size(Size::try_new(size.cols, size.rows)?)
                    .backend(backend);
                shell
                    .command()?
                    .spawn_with(options)
                    .context("无法启动本机 Shell")
            })
            .await??;
            let _ = output.send(Output::Opened).await;
            interact(session, input, &output).await
        };
        let reason = tokio::select! {
            _ = output.closed() => return,
            result = run => match result {
                Ok(Some(code)) => Output::ExitStatus(code),
                Ok(None) => return,
                Err(error) => Output::Closed(format!("{error:#}")),
            },
        };
        let _ = output.send(reason).await;
    });
    (send.into(), receive)
}

async fn interact(
    session: Session,
    mut commands: mpsc::UnboundedReceiver<Command>,
    output: &mpsc::Sender<Output>,
) -> Result<Option<u32>> {
    let mut parts = session.into_parts();
    let read = read_output(&mut parts.output, output);
    tokio::pin!(read);
    let write = async {
        while let Some(command) = commands.recv().await {
            match command {
                Command::Paste(text) => parts
                    .input
                    .write_all(text.as_bytes())
                    .await
                    .context("无法写入本机终端")?,
                Command::Input(bytes) => parts
                    .input
                    .write_all(&bytes)
                    .await
                    .context("无法写入本机终端")?,
                Command::Resize(grid) => parts
                    .controller
                    .resize(Size::try_new(grid.cols, grid.rows)?)
                    .context("无法调整本机终端大小")?,
            }
        }
        Ok::<_, anyhow::Error>(())
    };
    let status = tokio::select! {
        status = parts.child.wait() => status?,
        result = &mut read => {
            result?;
            return Ok(Some(parts.child.wait().await?.code()));
        }
        result = write => match (result, parts.child.try_wait()?) {
            (_, Some(status)) => status,
            (Ok(()), None) => return Ok(None),
            (Err(error), None) => return Err(error),
        },
    };
    // ConPTY may still have a final rendered frame after the root process exits.
    read.await?;
    Ok(Some(status.code()))
}

const COALESCE: Duration = Duration::from_micros(500);

struct Burst {
    last: Instant,
    bytes: usize,
}

impl Burst {
    fn new() -> Self {
        Self {
            last: Instant::now(),
            bytes: 0,
        }
    }

    fn pause_after(&mut self, count: usize, now: Instant) -> bool {
        const SMALL_READ: usize = 4 * 1024;
        let gap = now - self.last;
        self.last = now;
        let full = self.bytes == SMALL_READ;
        self.bytes = (self.bytes + count).min(SMALL_READ);
        if self.bytes < SMALL_READ || count >= SMALL_READ {
            return false;
        }
        // Keep the byte boundary even across idle gaps. Resetting it makes
        // the next burst wait longer to batch its first short writes.
        self.bytes = 0;
        full || gap < COALESCE
    }
}

async fn read_output(pipe: &mut OwnedReadHalf, output: &mpsc::Sender<Output>) -> Result<()> {
    let mut buffer = vec![0; 32 * 1024];
    let mut burst = Burst::new();
    let mut reports = super::reports::Reports::local();
    let host = env::var("COMPUTERNAME").unwrap_or_default();
    loop {
        let count = pipe.read(&mut buffer).await.context("无法读取本机终端")?;
        if count == 0
            || output
                .send(reports.packet(&host, Bytes::copy_from_slice(&buffer[..count])))
                .await
                .is_err()
        {
            return Ok(());
        }
        if burst.pause_after(count, Instant::now()) {
            // Deliver first, then let short writes accumulate even when the UI drains quickly.
            tokio::task::spawn_blocking(|| std::thread::sleep(COALESCE)).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaced_echoes_do_not_start_a_blocking_wait() {
        let mut burst = Burst::new();
        let mut now = burst.last;
        for _ in 0..426 {
            now += Duration::from_millis(5);
            assert!(!burst.pause_after(189, now));
        }
    }

    #[test]
    fn logs_after_idle_keep_the_first_batch_boundary() {
        let mut burst = Burst::new();
        let start = burst.last;
        assert!(!burst.pause_after(1024, start));
        let now = start + Duration::from_millis(20);
        assert!(!burst.pause_after(1536, now));
        assert!(burst.pause_after(1536, now + Duration::from_micros(100)));
        let now = now + Duration::from_millis(1);
        assert!(!burst.pause_after(32768, now));
        assert!(burst.pause_after(256, now + Duration::from_millis(1)));
    }
}
