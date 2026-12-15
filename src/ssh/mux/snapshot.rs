use std::collections::HashSet;

use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
use russh::{Channel, client};

use super::{Control, INVALID, Lines, MAX_PANES, RemoteWindow, Request, SessionName, WINDOW};

const HISTORY: usize = 500;
const VIEW: &str = "#{pane_id} #{pane_height} #{cursor_x} #{cursor_y} #{alternate_on} #{cursor_flag} #{keypad_cursor_flag} #{mouse_standard_flag} #{mouse_button_flag} #{mouse_all_flag} #{mouse_sgr_flag} #{history_size} #{alternate_saved_x} #{alternate_saved_y}";

pub(super) async fn handshake(
    channel: &mut Channel<client::Msg>,
    name: &SessionName,
    request: Option<&Request>,
) -> Result<Control> {
    let mut lines = Lines::default();
    lines.reply(channel, 0).await?;
    if matches!(request, Some(Request::Attach(_))) {
        // The guarded attach has one reply for if-shell and one for its branch.
        lines
            .reply(channel, 0)
            .await
            .context("此 tmux 会话已更改或正被使用，请刷新列表")?;
    }
    channel
        .data_bytes(
            b"display-message -p '#{session_name} #{session_attached} #{session_windows} #{pid} #{session_id} #{session_created}'\n"
                .as_slice(),
        )
        .await?;
    let info = lines.reply(channel, 1).await?;
    let mut fields = std::str::from_utf8(&info[0])?.split(' ');
    ensure!(fields.next() == Some(name.as_str()), "tmux 返回了其他会话");
    ensure!(
        fields.next() == Some("1"),
        "此 tmux 会话已在使用，请先断开原窗口"
    );
    let count = fields.next().context(INVALID)?.parse::<usize>()?;
    let identity = super::Identity {
        server: fields.next().context(INVALID)?.parse()?,
        session: super::id(fields.next(), '$')?,
        created: fields.next().context(INVALID)?.parse()?,
    };
    if let Some(Request::Attach(target)) = request {
        ensure!(identity == target.identity(), "tmux 会话已更改，请刷新列表");
    }
    ensure!(
        (1..=MAX_PANES).contains(&count),
        "复用会话最多支持 {MAX_PANES} 个窗格"
    );
    channel
        .data_bytes(format!(
            "set-option status off\nlist-windows -F '{WINDOW}'\n"
        ))
        .await?;
    lines.reply(channel, 0).await?;
    let mut windows = Vec::with_capacity(count);
    let mut panes = HashSet::new();
    let mut cells = 0usize;
    for row in lines.reply(channel, count).await? {
        let window = RemoteWindow::parse(&row)?;
        for id in window.layout.panes() {
            ensure!(panes.insert(id), "暂不支持链接到多个窗口的同一窗格");
            let size = window.layout.size(id).unwrap();
            cells += usize::from(size.cols) * usize::from(size.rows);
        }
        windows.push(window);
    }
    ensure!(windows.iter().filter(|w| w.active).count() == 1, INVALID);
    ensure!(
        panes.len() <= MAX_PANES,
        "复用会话最多支持 {MAX_PANES} 个窗格"
    );
    ensure!(cells <= 2_000_000, "tmux 窗口总尺寸过大");

    // Queue each display and capture together. Fixed row counts prevent terminal text
    // that looks like a protocol marker from being interpreted as a notification.
    let commands: String = panes.iter().copied().map(capture).collect();
    channel.data_bytes(commands).await?;
    for id in panes {
        let state = lines.reply(channel, 1).await?;
        let view = View::parse(&state[0])?;
        ensure!(view.pane == id, INVALID);
        let saved = lines.saved_screen(channel).await?;
        let rows = lines.reply(channel, view.rows + view.history).await?;
        lines.remember(id, view.render(&rows, &saved))?;
    }
    Ok(Control {
        identity,
        windows,
        lines,
        recovery: None,
    })
}

pub(super) fn capture(id: u32) -> String {
    format!(
        "display-message -p -t %{id} '{VIEW}'\ncapture-pane -p -a -q -e -t %{id}\ncapture-pane -p -e -S -{HISTORY} -t %{id}\n"
    )
}

pub(super) struct View {
    pub(super) pane: u32,
    pub(super) rows: usize,
    pub(super) history: usize,
    x: u16,
    y: u16,
    modes: [bool; 7],
    saved_cursor: Option<(u16, u16)>,
}

impl View {
    pub(super) fn parse(line: &[u8]) -> Result<Self> {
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
        let history = fields
            .next()
            .context(INVALID)?
            .parse::<usize>()?
            .min(HISTORY);
        let saved_cursor = if modes[0] {
            Some((
                fields.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                fields.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            ))
        } else {
            None
        };
        Ok(Self {
            saved_cursor,
            history,
            pane,
            rows,
            x,
            y,
            modes,
        })
    }

    pub(super) fn render(&self, rows: &[Bytes], saved: &[Bytes]) -> Vec<u8> {
        let mut data = Vec::new();
        let (history, rows) = rows.split_at(self.history);
        if !history.is_empty() {
            for line in history {
                data.extend_from_slice(line);
                data.extend_from_slice(b"\r\n");
            }
            // Scroll the last history row past the top of the restored viewport.
            for _ in 1..self.rows {
                data.extend_from_slice(b"\r\n");
            }
            data.extend_from_slice(b"\x1b[0m\x1b[H");
        }
        if let Some((x, y)) = self.saved_cursor {
            paint(&mut data, &saved[..saved.len().min(self.rows)], x, y);
        }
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
        paint(&mut data, rows, self.x, self.y);
        data
    }
}

fn paint(data: &mut Vec<u8>, rows: &[Bytes], x: u16, y: u16) {
    for (index, line) in rows.iter().enumerate() {
        if !line.is_empty() {
            data.extend_from_slice(format!("\x1b[{};1H", index + 1).as_bytes());
            data.extend_from_slice(line);
        }
    }
    data.extend_from_slice(
        format!(
            "\x1b[0m\x1b[{};{}H",
            y.saturating_add(1),
            x.saturating_add(1)
        )
        .as_bytes(),
    );
}
