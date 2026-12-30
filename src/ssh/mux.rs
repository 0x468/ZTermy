//! A private tmux control client for all windows of a named SSH session.
mod catalog;
mod clients;
pub mod layout;
mod recovery;
mod snapshot;
mod stream;
pub use catalog::{
    Change, PaneInfo, Request, Selection, SessionInfo, WindowInfo, validate_window_name,
};
pub use clients::{ClientId, Occupied};
use layout::Layout;
use snapshot::handshake;
#[cfg(test)]
mod tests;

use std::{fmt, str::FromStr, sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct Identity {
    pub server: u32,
    pub session: u32,
    pub created: u64,
}

pub struct Control {
    pub identity: Identity,
    pub client: ClientId,
    pub windows: Vec<RemoteWindow>,
    lines: Lines,
    recovery: Option<recovery::Batch>,
}

pub struct RemoteWindow {
    pub name: Option<String>,
    pub id: u32,
    pub active: bool,
    pub focused: u32,
    pub layout: Layout,
}

const INVALID: &str = "tmux 控制协议响应异常";
const WINDOW: &str = "#{window_id} #{window_active} #{pane_id} #{window_layout} #{?automatic-rename,,#{window_name}}";
pub const MAX_PANES: usize = 32;

impl RemoteWindow {
    fn parse(value: &[u8]) -> Result<Self> {
        let mut fields = std::str::from_utf8(value)?.splitn(5, ' ');
        let id = id(fields.next(), '@')?;
        let active = fields.next() == Some("1");
        let focused = self::id(fields.next(), '%')?;
        let layout: Layout = fields.next().context(INVALID)?.parse()?;
        let name = fields
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().filter(|c| !c.is_control()).take(80).collect());
        ensure!(layout.size(focused).is_some(), INVALID);
        Ok(Self {
            name,
            id,
            active,
            focused,
            layout,
        })
    }
}

fn id(value: Option<&str>, prefix: char) -> Result<u32> {
    value
        .and_then(|s| s.strip_prefix(prefix))
        .context(INVALID)?
        .parse()
        .context(INVALID)
}

pub(super) async fn attach(
    channel: &mut Channel<client::Msg>,
    name: &SessionName,
    grid: GridSize,
    utf8: bool,
    request: Option<&Request>,
) -> Result<Control> {
    let mut command = String::from("export PATH=\"$PATH:$HOME/.local/bin\"; ");
    let operation = if let Some(info) = request.and_then(Request::target) {
        catalog::attach_command(info, matches!(request, Some(Request::TakeOver(_))))
    } else {
        let auto = if matches!(request, Some(Request::Create(_))) {
            ""
        } else {
            " -A"
        };
        let locale = if utf8 {
            // 3.0 has no new-session -e. Scope the locale to the new shell,
            // including when the server is already running for another session.
            command.push_str(
                r#"case "$(tmux -V)" in "tmux 3.0"*) set -- env LC_CTYPE=C.UTF-8 "$SHELL" -l;; *) set -- -e LC_CTYPE=C.UTF-8;; esac; "#,
            );
            " \"$@\""
        } else {
            ""
        };
        format!(
            "new-session{auto} -s {name} -x {} -y {}{locale}",
            grid.cols, grid.rows
        )
    };
    // SSH exec has pipes, not a second PTY. -CC would configure a tty here.
    command.push_str(&format!(
        "exec tmux -L ztermy -f /dev/null -u -C {operation}"
    ));
    channel.exec(true, command).await?;
    super::wait_for_accept(channel, "服务器拒绝启动 tmux").await?;
    timeout(
        Duration::from_secs(15),
        handshake(channel, name, grid, request),
    )
    .await
    .context("等待 tmux 会话超时")?
}

pub enum Event {
    Data(u32, Bytes),
    Added(RemoteWindow),
    Layout(u32, Layout),
    Removed(u32),
    Rejected,
    Recovered(u32, Bytes),
    RecoveryDone,
}

impl Control {
    pub fn take_screen(&mut self, pane: u32) -> Option<Bytes> {
        self.lines.screens.remove(&pane).map(Into::into)
    }

    pub fn receive(&mut self, bytes: &[u8]) -> Result<Vec<Event>> {
        self.receive_for(bytes, |_| true)
    }

    pub fn receive_for(
        &mut self,
        bytes: &[u8],
        visible: impl Fn(u32) -> bool,
    ) -> Result<Vec<Event>> {
        self.lines.push(bytes);
        let mut events = Vec::new();
        // Ports become visible to the router only after this packet returns.
        let mut opening = Vec::new();
        while let Some(line) = self.lines.next()? {
            let before = events.len();
            if let Some(batch) = &mut self.recovery
                && batch.consume(&line, &mut events)
            {
                if let Some(Event::Recovered(id, _)) = events.get(before) {
                    opening.push(*id);
                }
                if batch.done() {
                    self.recovery = None;
                }
                continue;
            }
            if let Some((id, encoded)) = stream::output(&line)? {
                if !visible(id) && !opening.contains(&id) {
                    continue;
                }
                let mut data = Vec::with_capacity(encoded.len());
                stream::unescape(encoded, &mut data)?;
                events.push(Event::Data(id, data.into()));
            } else if let Some(row) = line.strip_prefix(b"zt ") {
                let info = RemoteWindow::parse(row)?;
                opening.push(info.focused);
                events.push(Event::Added(info));
            } else if let Some(row) = line.strip_prefix(b"%layout-change ") {
                let mut fields = std::str::from_utf8(row)?.split(' ');
                let win = id(fields.next(), '@')?;
                let layout = fields.next().context(INVALID)?.parse()?;
                events.push(Event::Layout(win, layout));
            } else if let Some(row) = line
                .strip_prefix(b"%window-close ")
                .or_else(|| line.strip_prefix(b"%unlinked-window-close "))
            {
                events.push(Event::Removed(id(Some(std::str::from_utf8(row)?), '@')?));
            } else if line.starts_with(b"%exit ") && line.windows(7).any(|part| part == b"too far")
            {
                anyhow::bail!("tmux 输出积压，请重新连接以恢复画面");
            } else if line.starts_with(b"%error ") {
                events.push(Event::Rejected);
            }
        }
        Ok(events)
    }
}

#[derive(Clone, Copy)]
pub enum Create {
    Window,
    Split { horizontal: bool, before: bool },
}

impl Create {
    pub fn command(self, pane: u32) -> String {
        let op = match self {
            Self::Window => "new-window".to_owned(),
            Self::Split { horizontal, before } => {
                let axis = if horizontal { "-h" } else { "-v" };
                let side = if before { " -b" } else { "" };
                format!("split-window {axis}{side} -t %{pane}")
            }
        };
        format!("{op} -c '#{{pane_current_path}}' -P -F 'zt {WINDOW}'\n")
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

// capture-pane omits bracketed paste. Let tmux consult the live PTY once per paste.
// Only the final SSH chunk ends the control line. A disconnect before then creates
// no buffer, and a pane that disappeared in transit must not leave one behind.
pub fn paste(pane: u32, text: &str) -> impl Iterator<Item = Vec<u8>> {
    const CHUNK: usize = 4096;
    let mut bytes = text.bytes().filter(|b| !matches!(b, 0 | 3 | 27)).peekable();
    let name = uuid::Uuid::new_v4().simple();
    let mut start = format!(
        "if-shell -F -t %{pane} '#{{==:#{{pane_id}}/#{{pane_dead}},%{pane}/0}}' \
         {{ set-buffer -b zt-{name} -- \""
    )
    .into_bytes();
    let end = format!("\" ; paste-buffer -p -d -b zt-{name} -t %{pane} }}\n");
    std::iter::from_fn(move || {
        bytes.peek()?;
        let mut chunk = std::mem::take(&mut start);
        chunk.reserve(4 * text.len().min(CHUNK) + end.len());
        for b in bytes.by_ref().take(CHUNK) {
            chunk.extend_from_slice(&[
                b'\\',
                b'0' + (b >> 6),
                b'0' + ((b >> 3) & 7),
                b'0' + (b & 7),
            ]);
        }
        if bytes.peek().is_none() {
            chunk.extend_from_slice(end.as_bytes());
        }
        Some(chunk)
    })
}
