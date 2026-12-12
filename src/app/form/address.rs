use std::net::Ipv6Addr;

use anyhow::{Context as _, Result, ensure};
use gpui_kit::*;
use ztermy::ssh::Endpoint;

use super::{Pane, SavedView};

struct Address<'a> {
    host: &'a str,
    user: Option<&'a str>,
    port: u16,
}

const INVALID: &str = "请粘贴主机地址，例如 user@host:22";

// A plain hostname or bare IPv6 literal stays in the editor's normal paste path.
fn address(text: &str) -> Result<Option<Address<'_>>> {
    let text = text.trim();
    let uri = text.split_once("://");
    let value = if let Some((scheme, authority)) = uri {
        ensure!(scheme.eq_ignore_ascii_case("ssh"), INVALID);
        authority.strip_suffix('/').unwrap_or(authority)
    } else {
        text
    };
    ensure!(
        !value.contains(['/', '\\', '?', '#'])
            && !value.contains(|c: char| c.is_whitespace() || c.is_control()),
        INVALID
    );
    let (user, target) = match value.split_once('@') {
        Some((user, target)) => {
            ensure!(
                !user.is_empty() && !user.contains([':', '%']) && !target.contains('@'),
                INVALID
            );
            (Some(user), target)
        }
        None => (None, value),
    };
    let (host, port) = host_port(target)?;
    ensure!(
        !host.is_empty()
            && !host.starts_with('-')
            && host
                .chars()
                .all(|c| c.is_alphanumeric() || ".-_:".contains(c)),
        INVALID
    );
    if uri.is_none() && user.is_none() && port.is_none() {
        return Ok(None);
    }
    Ok(Some(Address {
        user,
        host,
        port: port.map(Endpoint::parse_port).transpose()?.unwrap_or(22),
    }))
}

fn host_port(target: &str) -> Result<(&str, Option<&str>)> {
    if let Some(literal) = target.strip_prefix('[') {
        let (host, suffix) = literal.split_once(']').context(INVALID)?;
        ensure!(host.parse::<Ipv6Addr>().is_ok(), INVALID);
        if suffix.is_empty() {
            return Ok((host, None));
        }
        return Ok((host, Some(suffix.strip_prefix(':').context(INVALID)?)));
    }
    if let Some((host, port)) = target.split_once(':') {
        if !port.contains(':') {
            return Ok((host, Some(port)));
        }
        ensure!(target.parse::<Ipv6Addr>().is_ok(), INVALID);
    }
    Ok((target, None))
}

impl Pane {
    pub(super) fn paste_address(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let host = self.form.host.read(cx);
        if host.is_composing() || host.selected_range() != (0..host.text().len()) {
            return false;
        }
        let Some(text) = item.text() else {
            return false;
        };
        let address = match address(&text) {
            Ok(None) => return false,
            Ok(Some(address)) => address,
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
                return true;
            }
        };
        self.form.host.update(cx, |field, cx| {
            field.replace_all(address.host.to_owned(), window, cx)
        });
        self.form.port.update(cx, |field, cx| {
            field.replace_all(address.port.to_string(), window, cx)
        });
        if let Some(user) = address.user {
            self.form.user.update(cx, |field, cx| {
                field.replace_all(user.to_owned(), window, cx)
            });
        }
        if self.form.secret.read(cx).text().len() != 0 {
            self.reset_secret(window, cx);
        }
        if self.form.user.read(cx).value().trim().is_empty() {
            window.focus(&self.form.user.focus_handle(cx), cx);
        } else if !matches!(self.saved_view, SavedView::Edit(_)) {
            window.focus(&self.form.secret.focus_handle(cx), cx);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn an_ipv6_tail_is_never_mistaken_for_a_port() {
        assert!(address("2001:db8::2022").unwrap().is_none());
        let bare = address("dev@2001:db8::2022").unwrap().unwrap();
        assert_eq!((bare.host, bare.port), ("2001:db8::2022", 22));
        let uri = address(" ssh://dev@[2001:db8::1]:2022/\r\n")
            .unwrap()
            .unwrap();
        assert_eq!(
            (uri.user, uri.host, uri.port),
            (Some("dev"), "2001:db8::1", 2022)
        );
    }

    #[test]
    fn pasted_destinations_do_not_import_credentials_or_commands() {
        for text in [
            "ssh://user:secret@node",
            "user:secret@node",
            "ssh://user@host/path",
            "ssh user@host",
            "user@host\nid",
            "user@host;id",
            "user@[::1]2200",
            "user@node:0",
            "node:65536",
        ] {
            assert!(address(text).is_err());
        }
    }
}
