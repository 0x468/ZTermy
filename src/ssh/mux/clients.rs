use std::{fmt, str::FromStr, time::Duration};

use anyhow::{Context, Result, ensure};
use russh::{Channel, client};

use super::{INVALID, Lines, MAX_PANES, Request, SessionInfo, SessionName, catalog};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ClientId {
    pid: u32,
    created: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Client {
    id: ClientId,
    name: String,
}

impl FromStr for Client {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        let mut fields = value.splitn(3, ' ');
        let pid = fields.next().context(INVALID)?.parse().context(INVALID)?;
        let created = fields.next().context(INVALID)?.parse().context(INVALID)?;
        let name = fields.next().context(INVALID)?.to_owned();
        Ok(Self {
            id: ClientId { pid, created },
            name,
        })
    }
}

/// The precise clients present when the user was offered a takeover.
#[derive(Clone, Debug)]
pub struct Occupied {
    pub session: SessionInfo,
    pub(super) saved: Option<(u32, Vec<u32>)>,
}

impl fmt::Display for Occupied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tmux 会话「{}」正在使用中", self.session.name)
    }
}

impl std::error::Error for Occupied {}

impl Occupied {
    pub fn new(session: SessionInfo) -> Self {
        Self {
            session,
            saved: None,
        }
    }

    pub(in crate::ssh) fn restore(session: SessionInfo, focus: u32, peers: Vec<u32>) -> Self {
        Self {
            session,
            saved: Some((focus, peers)),
        }
    }
}

async fn inspect(
    lines: &mut Lines,
    channel: &mut Channel<client::Msg>,
    name: &SessionName,
) -> Result<(SessionInfo, ClientId)> {
    channel
        .data_bytes(format!(
            "display-message -p '#{{client_pid}} tmux #{{version}}\t{}'\n\
             list-clients -t '={name}' -F '#{{client_pid}} #{{client_created}} #{{client_name}}'\n",
            catalog::FORMAT
        ))
        .await?;
    let info = lines.reply(channel, 1).await?;
    let (pid, row) = std::str::from_utf8(&info[0])?
        .split_once(' ')
        .context(INVALID)?;
    let pid = pid.parse::<u32>().context(INVALID)?;
    let mut session: SessionInfo = row.parse()?;
    ensure!(&session.name == name, "tmux 返回了其他会话");
    ensure!(
        session.panes <= MAX_PANES,
        "复用会话最多支持 {MAX_PANES} 个窗格"
    );
    let mut own = None;
    for row in lines.variable_reply(channel).await? {
        let client: Client = std::str::from_utf8(&row)?.parse()?;
        if client.id.pid == pid {
            own = Some(client.id);
        } else {
            session.clients.push(client);
        }
    }
    Ok((session, own.context(INVALID)?))
}

pub(super) async fn claim(
    lines: &mut Lines,
    channel: &mut Channel<client::Msg>,
    name: &SessionName,
    request: Option<&Request>,
) -> Result<(SessionInfo, ClientId)> {
    let (info, own) = inspect(lines, channel, name).await?;
    if let Some(target) = request.and_then(Request::target) {
        ensure!(
            info.identity() == target.identity(),
            "tmux 会话已更改，请刷新列表"
        );
    }
    if info.clients.is_empty() {
        return Ok((info, own));
    }
    // Join first so the session never loses its last client. Never use -d:
    // an unrelated client could have arrived while the dialog was open.
    let commands = takeover_commands(&info, request)?;
    channel.data_bytes(commands).await?;
    for _ in &info.clients {
        lines.reply(channel, 0).await?;
    }
    // tmux acknowledges detach before the old client finishes exiting.
    for delay in [0, 25, 75, 150, 250, 500] {
        if delay != 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        let (current, id) = inspect(lines, channel, name).await?;
        ensure!(
            current.identity() == info.identity() && id == own,
            "tmux 会话已更改，请重新接回"
        );
        if current.clients.is_empty() {
            return Ok((current, own));
        }
        ensure!(
            current.clients.iter().all(|c| info.clients.contains(c)),
            "其他客户端已接入，请重新接回"
        );
    }
    anyhow::bail!("旧 tmux 客户端尚未分离，请稍后重试")
}

fn takeover_commands(info: &SessionInfo, request: Option<&Request>) -> Result<String> {
    match request {
        Some(Request::TakeOver(approved)) => ensure!(
            info.clients
                .iter()
                .all(|c| approved.session.clients.contains(c)),
            "tmux 会话的客户端已更换，请重新接回"
        ),
        Some(Request::Reconnect(_, identity, client))
            if *identity == info.identity()
                && matches!(info.clients.as_slice(), [old] if old.id == *client) => {}
        _ => {
            let mut busy = info.clone();
            busy.attached = busy.clients.len();
            return Err(Occupied::new(busy).into());
        }
    }
    let mut commands = String::new();
    for client in &info.clients {
        // Only send canonical tmux control or Linux PTY names back to the parser.
        let name = &client.name;
        ensure!(
            *name == format!("client-{}", client.id.pid)
                || name
                    .strip_prefix("/dev/pts/")
                    .is_some_and(|n| n.parse::<u32>().is_ok()),
            "无法识别 tmux 客户端，请在原终端分离"
        );
        commands.push_str(&format!("detach-client -t {name}\n"));
    }
    Ok(commands)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> SessionInfo {
        let mut info: SessionInfo = "tmux 3.0a\t300 $4 120 0 @2%1/ build".parse().unwrap();
        info.clients.push("42 121 client-42".parse().unwrap());
        info
    }

    #[test]
    fn reconnect_only_reclaims_its_own_sole_client_even_when_tmux_counts_zero() {
        let mut info = session();
        let retry = Request::Reconnect(info.name.clone(), info.identity(), info.clients[0].id);
        let busy = |info: &SessionInfo, request| {
            takeover_commands(info, request)
                .unwrap_err()
                .downcast::<Occupied>()
                .unwrap()
                .session
                .attached
        };
        assert_eq!(busy(&info, None), 1);
        assert_eq!(
            takeover_commands(&info, Some(&retry)).unwrap(),
            "detach-client -t client-42\n"
        );
        info.created += 1;
        assert_eq!(busy(&info, Some(&retry)), 1);
        info.created -= 1;
        info.clients[0].id.created += 1;
        assert_eq!(busy(&info, Some(&retry)), 1);
        info.clients[0].id.created -= 1;
        info.clients.push("43 125 /dev/pts/2".parse().unwrap());
        assert_eq!(busy(&info, Some(&retry)), 2);
    }

    #[test]
    fn takeover_does_not_evict_a_replacement_or_accept_commands_in_a_client_name() {
        let mut info = session();
        info.clients.push("43 125 /dev/pts/2".parse().unwrap());
        let request = Request::TakeOver(Occupied::new(info.clone()));
        info.clients.remove(0);
        assert_eq!(
            takeover_commands(&info, Some(&request)).unwrap(),
            "detach-client -t /dev/pts/2\n"
        );
        info.clients[0] = "44 130 /dev/pts/2".parse().unwrap();
        assert!(takeover_commands(&info, Some(&request)).is_err());
        info.clients[0].name = "client-44 ; kill-server".into();
        let request = Request::TakeOver(Occupied::new(info.clone()));
        assert!(takeover_commands(&info, Some(&request)).is_err());
    }
}
