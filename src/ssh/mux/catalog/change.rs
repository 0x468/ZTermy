use anyhow::{Result, ensure};

use super::{Connection, STALE, SessionInfo, SessionName, guarded_command};
use crate::ssh::mux::MAX_PANES;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Change {
    RenameSession(SessionName),
    RenameWindow(u32, String),
    KillWindow(u32),
    KillPane(u32),
    NewWindow,
    Split(u32, bool),
}

// The same text passes through the SSH shell, the tmux command parser and
// format expansion. Keep a small literal alphabet including CJK and spaces.
pub fn validate_window_name(value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty()
            && !value.trim_start().starts_with('-')
            && value.chars().count() <= 80
            && value
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-')),
        "窗口名限 1–80 个字母、数字、汉字、空格、点、下划线或连字符，不能以连字符开头"
    );
    Ok(())
}

impl Change {
    fn command(&self, info: &SessionInfo) -> Result<String> {
        ensure!(info.attached <= 1, STALE);
        if matches!(self, Self::NewWindow | Self::Split(..)) {
            ensure!(
                info.panes < MAX_PANES,
                "复用会话最多支持 {MAX_PANES} 个窗格"
            );
        }
        // @ and % IDs are global to the server. Bind every target to this
        // session's immutable layout, which is compared again on the server.
        match self {
            Self::RenameWindow(id, _) | Self::KillWindow(id) => {
                let prefix = format!("@{id}%");
                ensure!(
                    info.layout
                        .split_terminator('/')
                        .any(|w| w.starts_with(&prefix)),
                    STALE
                );
            }
            Self::KillPane(id) | Self::Split(id, _) => {
                let target = id.to_string();
                ensure!(
                    info.layout
                        .split_terminator('/')
                        .flat_map(|w| w.split('%').skip(1))
                        .any(|p| p == target),
                    STALE
                );
            }
            _ => {}
        }
        let session = info.id;
        let op = match self {
            Self::RenameSession(name) => format!("rename-session -t \\${session} {name}"),
            Self::RenameWindow(id, name) => {
                validate_window_name(name)?;
                format!("rename-window -t @{id} \"{}\"", name.trim())
            }
            Self::KillWindow(id) => format!("kill-window -t @{id}"),
            Self::KillPane(id) => format!("kill-pane -t %{id}"),
            Self::NewWindow => {
                format!("new-window -d -t \\${session}: -c \"#{{pane_current_path}}\"")
            }
            Self::Split(id, horizontal) => {
                let axis = if *horizontal { "-h" } else { "-v" };
                format!("split-window -d {axis} -t %{id} -c \"#{{pane_current_path}}\"")
            }
        };
        Ok(guarded_command(
            info,
            info.attached,
            &format!("{op} ; display-message -p changed"),
        ))
    }
}

impl Connection {
    pub async fn change_mux(&self, info: &SessionInfo, change: &Change) -> Result<()> {
        let result = self.mux_exec(&change.command(info)?).await?;
        ensure!(result.exit_status()? == 0, "tmux 未能完成操作，请刷新列表");
        ensure!(result.stdout == b"changed\n", STALE);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_only_target_snapshot_members_and_check_clients_and_links() {
        let mut info: SessionInfo = "300 $4 123 1 @13%17%2/@2%0/ test".parse().unwrap();
        assert!(Change::KillPane(7).command(&info).is_err());
        assert!(Change::KillWindow(1).command(&info).is_err());
        let cmd = Change::KillPane(17).command(&info).unwrap();
        assert!(cmd.contains("#{W:#{window_linked}},300 $4 123 1 @13%17%2/@2%0/ test 00}"));
        assert!(cmd.contains("'kill-pane -t %17 ; display-message -p changed'"));
        info.attached = 2;
        assert!(Change::KillPane(17).command(&info).is_err());
    }

    #[test]
    fn window_names_are_literal_through_both_command_parsers() {
        let info: SessionInfo = "300 $4 123 0 @13%17%2/ test".parse().unwrap();
        for bad in [
            "",
            "   ",
            "-a",
            "logs;kill-session",
            "'",
            "\"",
            "#(id)",
            "$USER",
            "x\nend",
            "\\",
        ] {
            assert!(
                Change::RenameWindow(13, bad.to_owned())
                    .command(&info)
                    .is_err()
            );
        }
        let command = Change::RenameWindow(13, "开发 工作区-1".to_owned())
            .command(&info)
            .unwrap();
        assert!(command.contains("rename-window -t @13 \"开发 工作区-1\""));
    }
}
