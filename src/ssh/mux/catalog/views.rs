use std::collections::HashMap;

use anyhow::{Context, Result, ensure};

use super::{INVALID, SessionInfo};
use crate::ssh::mux::{id, layout::Layout};

// Client counts precede the display-only window and pane details.
pub(super) const DETAILS: &str = r"\; list-clients -F 'C #{session_id} #{client_pid} #{client_created} #{client_name}' \; list-windows -a -F 'W #{session_id} #{window_id} #{window_index} #{pane_id} #{window_layout} #{automatic-rename} #{window_name}' \; list-panes -a -F 'P #{session_id} #{window_id} #{pane_id} #{pane_index} #{pane_current_command}'";

#[derive(Clone, Debug)]
pub struct WindowInfo {
    pub id: u32,
    pub index: u32,
    pub name: String,
    pub automatic: bool,
    pub focused: u32,
    pub layout: Layout,
    pub panes: Vec<PaneInfo>,
}

#[derive(Clone, Debug)]
pub struct PaneInfo {
    pub id: u32,
    pub index: u32,
    pub command: String,
}

fn label(raw: Option<&str>) -> String {
    raw.unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect()
}

pub(super) fn parse<'a>(rows: impl Iterator<Item = &'a str>) -> Result<Vec<SessionInfo>> {
    let mut sessions: Vec<SessionInfo> = Vec::new();
    let mut indices: HashMap<u32, usize> = HashMap::new();
    let mut windows = HashMap::new();
    for line in rows {
        if let Some(client) = line.strip_prefix("C ") {
            let (session, client) = client.split_once(' ').context(INVALID)?;
            let session = id(Some(session), '$')?;
            let info = &mut sessions[*indices.get(&session).context(INVALID)?];
            info.clients.push(client.parse()?);
            info.attached = info.clients.len();
            continue;
        }
        if !line.starts_with("W ") && !line.starts_with("P ") {
            let mut info: SessionInfo = line.parse()?;
            // Unsized control clients are missing from session_attached on 3.0a.
            // Use list-clients for the UI, keep the format for atomic guards.
            info.attached = 0;
            indices.insert(info.id, sessions.len());
            sessions.push(info);
            continue;
        }
        let mut fields = line[2..].splitn(3, ' ');
        let session = id(fields.next(), '$')?;
        let window = id(fields.next(), '@')?;
        let info = &mut sessions[*indices.get(&session).context(INVALID)?];
        let row = fields.next().context(INVALID)?;
        if line.starts_with("W ") {
            let mut fields = row.splitn(5, ' ');
            let index = fields.next().context(INVALID)?.parse()?;
            let focused = id(fields.next(), '%')?;
            let layout: Layout = fields.next().context(INVALID)?.parse()?;
            let automatic = fields.next().context(INVALID)? == "1";
            let name = label(fields.next());
            ensure!(layout.size(focused).is_some(), INVALID);
            windows.insert((session, window), info.views.len());
            info.views.push(WindowInfo {
                id: window,
                index,
                focused,
                layout,
                automatic,
                name,
                panes: Vec::new(),
            });
        } else {
            let pos = *windows.get(&(session, window)).context(INVALID)?;
            let mut fields = row.splitn(3, ' ');
            let pane = id(fields.next(), '%')?;
            let index = fields.next().context(INVALID)?.parse()?;
            let command = label(fields.next());
            info.views[pos].panes.push(PaneInfo {
                id: pane,
                index,
                command,
            });
        }
    }
    for info in &sessions {
        for view in &info.views {
            let mut ids = view.layout.panes();
            ids.sort_unstable();
            let mut listed: Vec<_> = view.panes.iter().map(|p| p.id).collect();
            listed.sort_unstable();
            ensure!(ids == listed, "tmux 窗格已变更，请刷新");
        }
    }
    Ok(sessions)
}

#[test]
fn window_names_and_processes_stay_with_their_own_session() {
    let list = parse(
        [
            "tmux 3.3a\t300 $0 123 1 @0%0%1/ build",
            "tmux 3.3a\t300 $1 124 1 @2%2/ dev",
            "W $1 @2 3 %2 b25f,80x24,0,0,2 1 shell",
            "W $0 @0 1 %1 8205,80x24,0,0{40x24,0,0,0,39x24,41,0,1} 0 work tree",
            "P $0 @0 %0 0 bash",
            "P $1 @2 %2 0 nvim",
            "P $0 @0 %1 1 tail",
        ]
        .into_iter(),
    )
    .unwrap();
    assert!(!list[0].views[0].automatic);
    assert!(list[1].views[0].automatic);
    assert_eq!(list[0].views[0].name, "work tree");
    assert_eq!(list[0].views[0].panes[1].command, "tail");
    assert_eq!(list[1].views[0].panes[0].command, "nvim");
}
