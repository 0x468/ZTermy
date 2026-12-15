//! One private tmux pane per named terminal. Only the control protocol crosses SSH.
mod stream;
#[cfg(test)]
mod tests;

use std::{fmt, str::FromStr, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
use russh::{Channel, client};
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

use self::stream::Lines;
use crate::terminal::GridSize;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct SessionName(Arc<String>);

impl FromStr for SessionName {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        value.to_owned().try_into()
    }
}

impl TryFrom<String> for SessionName {
    type Error = anyhow::Error;

    fn try_from(value: String) -> Result<Self> {
        // Also the grammar at both command boundaries (remote shell and tmux target).
        ensure!(
            (1..=64).contains(&value.len())
                && !value.starts_with('-')
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
            "tmux 会话名限 1–64 位字母、数字、下划线或连字符，不能以连字符开头"
        );
        Ok(Self(Arc::new(value)))
    }
}

impl SessionName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SessionName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub struct Control {
    lines: Lines,
    pane: u32,
    initial: Bytes,
}

const INVALID: &str = "tmux 控制协议响应异常";

pub(super) async fn attach(
    channel: &mut Channel<client::Msg>,
    name: &SessionName,
    grid: GridSize,
    utf8: bool,
) -> Result<Control> {
    // SSH exec has pipes, not a second PTY. -CC would configure a tty here.
    // The shared tmux server may have started with another session's locale.
    let locale = if utf8 { " -e LC_CTYPE=C.UTF-8" } else { "" };
    let command = format!(
        "export PATH=\"$PATH:$HOME/.local/bin\"; exec tmux -L ztermy -f /dev/null -u -C new-session -A -s {name} -x {} -y {}{locale}",
        grid.cols, grid.rows
    );
    channel.exec(true, command).await?;
    super::wait_for_accept(channel, "服务器拒绝启动 tmux").await?;
    timeout(Duration::from_secs(10), handshake(channel, name, grid))
        .await
        .context("等待 tmux 会话超时")?
}

async fn handshake(
    channel: &mut Channel<client::Msg>,
    name: &SessionName,
    grid: GridSize,
) -> Result<Control> {
    let mut lines = Lines::default();
    lines.reply(channel, 0).await?;
    // Check ownership before changing the grid or sending any keystroke.
    channel.data_bytes(b"display-message -p '#{session_name} #{session_attached} #{session_windows} #{window_panes}'\n".as_slice()).await?;
    let info = lines.reply(channel, 1).await?;
    let info = std::str::from_utf8(&info[0]).context(INVALID)?;
    let mut fields = info.split(' ');
    ensure!(fields.next() == Some(name.as_str()), "tmux 返回了其他会话");
    ensure!(
        fields.next() == Some("1"),
        "此 tmux 会话已在使用，请先断开原窗口"
    );
    ensure!(
        fields.eq(["1", "1"]),
        "此会话含有多个窗口或窗格，暂不支持接入"
    );

    let mut commands = b"set-option status off\n".to_vec();
    commands.extend_from_slice(&resize(grid));
    commands.extend_from_slice(b"display-message -p '#{pane_id} #{pane_height} #{cursor_x} #{cursor_y} #{alternate_on} #{cursor_flag} #{keypad_cursor_flag} #{mouse_standard_flag} #{mouse_button_flag} #{mouse_all_flag} #{mouse_sgr_flag}'\ncapture-pane -p -e\n");
    channel.data_bytes(commands).await?;
    lines.reply(channel, 0).await?;
    lines.reply(channel, 0).await?;
    let state = lines.reply(channel, 1).await?;
    let state = View::parse(&state[0])?;
    // A capture is a full screen of rows, including blank rows. It may itself
    // contain protocol-looking text such as "%end" and "%output".
    let screen = lines.reply(channel, state.rows).await?;
    Ok(Control {
        lines,
        pane: state.pane,
        initial: state.render(&screen),
    })
}

struct View {
    pane: u32,
    rows: usize,
    x: u16,
    y: u16,
    modes: [bool; 7],
}

impl View {
    fn parse(line: &[u8]) -> Result<Self> {
        let line = std::str::from_utf8(line).context(INVALID)?;
        let mut fields = line.split(' ');
        let pane = fields
            .next()
            .and_then(|id| id.strip_prefix('%'))
            .context(INVALID)?
            .parse()
            .context(INVALID)?;
        let mut number = || {
            fields
                .next()
                .context(INVALID)?
                .parse::<u16>()
                .context(INVALID)
        };
        let rows = usize::from(number()?);
        let x = number()?;
        let y = number()?;
        ensure!(usize::from(y) < rows, INVALID);
        let mut modes = [false; 7];
        for mode in &mut modes {
            *mode = match fields.next() {
                Some("0") => false,
                Some("1") => true,
                _ => bail!(INVALID),
            };
        }
        Ok(Self {
            pane,
            rows,
            x,
            y,
            modes,
        })
    }

    fn render(&self, rows: &[Bytes]) -> Bytes {
        let mut data = Vec::new();
        for (enabled, code) in self
            .modes
            .into_iter()
            .zip([1049, 25, 1, 1000, 1002, 1003, 1006])
        {
            if enabled {
                data.extend_from_slice(format!("\x1b[?{code}h").as_bytes());
            } else if code == 25 {
                data.extend_from_slice(b"\x1b[?25l");
            }
        }
        for (index, line) in rows.iter().enumerate() {
            if !line.is_empty() {
                data.extend_from_slice(format!("\x1b[{};1H", index + 1).as_bytes());
                data.extend_from_slice(line);
            }
        }
        data.extend_from_slice(
            format!("\x1b[0m\x1b[{};{}H", self.y + 1, self.x.saturating_add(1)).as_bytes(),
        );
        data.into()
    }
}

pub fn resize(size: GridSize) -> Vec<u8> {
    format!("refresh-client -C {},{}\n", size.cols, size.rows).into_bytes()
}

impl Control {
    pub fn pane(&self) -> u32 {
        self.pane
    }

    pub fn initial(&mut self) -> Result<Bytes> {
        let initial = std::mem::take(&mut self.initial);
        let extra = self.receive(&[])?;
        if extra.is_empty() {
            return Ok(initial);
        }
        let mut data = initial.to_vec();
        data.extend_from_slice(&extra);
        Ok(data.into())
    }

    pub fn receive(&mut self, bytes: &[u8]) -> Result<Bytes> {
        self.lines.push(bytes);
        let mut data = Vec::new();
        while let Some(line) = self.lines.next()? {
            if let Some(payload) = line.strip_prefix(b"%output %") {
                let space = payload.iter().position(|b| *b == b' ').context(INVALID)?;
                let id = std::str::from_utf8(&payload[..space])
                    .context(INVALID)?
                    .parse::<u32>()
                    .context(INVALID)?;
                ensure!(id == self.pane, "远端 tmux 窗格已更改");
                stream::unescape(&payload[space + 1..], &mut data)?;
            } else if line.starts_with(b"%error ") {
                bail!("tmux 拒绝了终端操作");
            }
        }
        Ok(data.into())
    }
}

// Hex keys preserve arbitrary bytes (including NUL, Enter, quotes and Ctrl+B)
// without interpolating any user input into the tmux command language.
pub fn input(pane: u32, bytes: &[u8]) -> Vec<u8> {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut command = format!("send-keys -t %{pane} -H").into_bytes();
    command.reserve(bytes.len() * 3 + 1);
    for &byte in bytes {
        command.extend_from_slice(&[
            b' ',
            HEX[usize::from(byte >> 4)],
            HEX[usize::from(byte & 15)],
        ]);
    }
    command.push(b'\n');
    command
}

// capture-pane omits the bracketed-paste state. Until an application reasserts it,
// have tmux consult the live PTY mode. Each private buffer is consumed immediately.
pub fn paste(pane: u32, mut text: &str) -> impl Iterator<Item = Vec<u8>> {
    std::iter::from_fn(move || {
        while !text.is_empty() {
            let (piece, rest) = text.split_at(text.floor_char_boundary(4096));
            text = rest;
            let mut command = format!("set-buffer -b zt-{pane} -- \"").into_bytes();
            let prefix = command.len();
            command.reserve(4 * piece.len());
            for b in piece.bytes().filter(|b| !matches!(b, 0 | 3 | 27)) {
                command.extend_from_slice(&[
                    b'\\',
                    b'0' + (b >> 6),
                    b'0' + ((b >> 3) & 7),
                    b'0' + (b & 7),
                ]);
            }
            if command.len() > prefix {
                command.extend_from_slice(
                    format!("\" ; paste-buffer -p -d -b zt-{pane} -t %{pane}\n").as_bytes(),
                );
                return Some(command);
            }
        }
        None
    })
}
