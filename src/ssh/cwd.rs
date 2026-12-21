//! Read-only fallback for the attached file panel. Never send text to the PTY.
use std::time::Duration;

use russh_sftp::protocol::SftpString;
use tokio::time::timeout;

use super::{Connection, mux::Identity, query::Output};

// The command and the PTY must be siblings under the same OpenSSH process.
// Count *all* PTYs before checking the foreground shell: another tab may be
// running an editor. Never pick the first process owned by the login user.
const SHELL: &str = r#"exec sh -c '
export LC_ALL=C
rows=$(ps --ppid "$PPID" -o tty=,sid=,tpgid=) || exit 1
printf "%s\n" "$rows" | (
    found=
    while read -r tty sid fg; do
        [ "$tty" != "?" ] || continue
        [ -z "$found" ] && [ "$fg" -gt 0 ] || exit 1
        found=$fg
        terminal=$tty
        session=$sid
    done
    [ -n "$found" ] || exit 1
    # A nested shell owns the foreground group while the login shell waits.
    ps -p "$found" -o tty=,sid=,tpgid=,comm= | (
        read -r tty sid fg name || exit 1
        [ "$tty:$sid:$fg" = "$terminal:$session:$found" ] || exit 1
        case "$name" in bash|zsh|fish|sh|dash|ksh) ;; *) exit 1 ;; esac
        printf "shell "
        readlink "/proc/$found/cwd"
    )
)'"#;

fn command(target: Option<(Identity, u32)>) -> String {
    match target {
        None => SHELL.to_owned(),
        Some((_, pane)) => format!(
            "export PATH=\"$PATH:$HOME/.local/bin\" LC_ALL=C; \
             exec tmux -L ztermy -u display-message -p -t %{pane} \
             '#{{pid}} #{{session_id}} #{{session_created}} #{{pane_id}} #{{pane_current_command}} #{{pane_current_path}}'"
        ),
    }
}

fn directory(output: Output, target: Option<(Identity, u32)>) -> Option<SftpString> {
    if output.status != Some(0) || !output.stderr.is_empty() {
        return None;
    }
    let line = output.stdout.strip_suffix(b"\n")?;
    let path = if let Some((id, pane)) = target {
        let prefix = format!("{} ${} {} %{pane} ", id.server, id.session, id.created);
        let mut fields = line
            .strip_prefix(prefix.as_bytes())?
            .splitn(2, |b| *b == b' ');
        match fields.next()? {
            b"bash" | b"zsh" | b"fish" | b"sh" | b"dash" | b"ksh" => fields.next()?,
            _ => return None,
        }
    } else {
        line.strip_prefix(b"shell ")?
    };
    (path.starts_with(b"/") && path.len() <= 4096 && !path.iter().any(u8::is_ascii_control))
        .then(|| path.to_vec().into())
}

impl Connection {
    pub async fn shell_directory(&self, target: Option<(Identity, u32)>) -> Option<SftpString> {
        let output = timeout(Duration::from_secs(3), self.query(command(target), 4608))
            .await
            .ok()?
            .ok()?;
        directory(output, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(line: &str) -> Output {
        Output {
            stdout: line.as_bytes().to_vec(),
            status: Some(0),
            ..Default::default()
        }
    }

    #[test]
    fn never_navigate_to_a_partial_or_ambiguous_reply() {
        assert_eq!(
            directory(response("shell /目录 a \n"), None),
            Some("/目录 a ".into())
        );
        for reply in [
            "shell /a",
            "shell ~\n",
            "shell /a\nshell /b\n",
            "shell /a\0\n",
            "banner\nshell /a\n",
        ] {
            assert!(directory(response(reply), None).is_none());
        }
        let mut failed = response("shell /a\n");
        failed.status = Some(1);
        assert!(directory(failed, None).is_none());
    }

    #[test]
    fn a_reused_pane_or_foreground_ssh_client_cannot_redirect_files() {
        let target = Some((
            Identity {
                server: 13,
                session: 4,
                created: 25,
            },
            7,
        ));
        assert_eq!(
            directory(response("13 $4 25 %7 bash /one two\n"), target),
            Some("/one two".into())
        );
        for row in [
            "13 $4 25 %8 bash",
            "13 $4 25 %7 ssh",
            "13 $4 26 %7 bash",
            "19 $4 25 %7 bash",
            "13 $5 25 %7 bash",
        ] {
            assert!(directory(response(&format!("{row} /tmp\n")), target).is_none());
        }
    }
}
