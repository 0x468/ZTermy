use std::net::Ipv6Addr;

use anyhow::{Context as _, Result, ensure};
use gpui_kit::{component::input::InputState, *};
use ztermy::ssh::Endpoint;

use super::{Pane, SavedView};

struct Address<'a> {
    host: &'a str,
    user: Option<&'a str>,
    port: u16,
}

const INVALID: &str = "请输入主机地址，例如 user@host:22";

// A host without a user, scheme or port keeps the other fields untouched.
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
    if uri.is_none() && user.is_none() && port.is_none() {
        return Ok(None);
    }
    Ok(Some(Address {
        user,
        host,
        port: port.map(Endpoint::parse_port).transpose()?.unwrap_or(22),
    }))
}

fn host_char(c: char) -> bool {
    c.is_alphanumeric() || ".-_".contains(c)
}

fn ipv6_literal(host: &str) -> bool {
    let address = match host.split_once('%') {
        Some((address, zone)) if !zone.is_empty() && zone.chars().all(host_char) => address,
        Some(_) => return false,
        None => host,
    };
    address.parse::<Ipv6Addr>().is_ok()
}

fn host_port(target: &str) -> Result<(&str, Option<&str>)> {
    if let Some(literal) = target.strip_prefix('[') {
        let (host, suffix) = literal.split_once(']').context(INVALID)?;
        ensure!(ipv6_literal(host), INVALID);
        if suffix.is_empty() {
            return Ok((host, None));
        }
        return Ok((host, Some(suffix.strip_prefix(':').context(INVALID)?)));
    }
    let (host, port) = match target.split_once(':') {
        Some((_, rest)) if rest.contains(':') => {
            ensure!(ipv6_literal(target), INVALID);
            return Ok((target, None));
        }
        Some((host, port)) => (host, Some(port)),
        None => (target, None),
    };
    ensure!(
        !host.is_empty() && !host.starts_with('-') && host.chars().all(host_char),
        INVALID
    );
    Ok((host, port))
}

impl Pane {
    pub(in crate::app) fn advance_login(
        &mut self,
        field: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let form = &self.form;
        if field == &form.port {
            if let Err(error) = Endpoint::parse_port(&form.port.read(cx).value()) {
                self.error = Some(error.to_string());
                cx.notify();
                return true;
            }
        } else if field != &form.host && field != &form.user {
            return false;
        }
        let missing_user = form.user.read(cx).value().trim().is_empty();
        let next = if missing_user && field != &form.user {
            form.user.focus_handle(cx)
        } else if !missing_user && !form.key_auth && form.secret.read(cx).text().len() == 0 {
            form.secret.focus_handle(cx)
        } else {
            return false;
        };
        let text = form.host.read(cx).value();
        if text.trim().is_empty() {
            return false;
        }
        if !self.apply_address(&text, window, cx) {
            window.focus(&next, cx);
        }
        true
    }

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
        self.apply_address(&text, window, cx)
    }

    pub(in crate::app) fn resolve_typed_address(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = self.form.host.read(cx).value();
        !text.trim().is_empty() && self.apply_address(&text, window, cx)
    }

    fn apply_address(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let address = match address(text) {
            Ok(None) => return false,
            Ok(Some(address)) => address,
            Err(error) => {
                self.error = Some(error.to_string());
                window.focus(&self.form.host.focus_handle(cx), cx);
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
    fn a_plain_host_preserves_the_form_but_an_explicit_target_supplies_defaults() {
        assert!(address("node").unwrap().is_none());
        let user = address("dev@node").unwrap().unwrap();
        assert_eq!((user.user, user.host, user.port), (Some("dev"), "node", 22));
        let port = address("node:2222").unwrap().unwrap();
        assert_eq!((port.user, port.host, port.port), (None, "node", 2222));
    }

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
    fn scoped_ipv6_keeps_the_interface_name_or_index() {
        assert!(address("fe80::1%12").unwrap().is_none());
        assert!(address("[fe80::1%ETH0]").unwrap().is_none());
        let target = address("dev@[fe80::1%ETH0]:2202").unwrap().unwrap();
        assert_eq!((target.host, target.port), ("fe80::1%ETH0", 2202));
    }

    #[test]
    fn invalid_destinations_do_not_import_credentials_or_commands() {
        for text in [
            "ssh://user:secret@node",
            "user:secret@node",
            "ssh://user@host/path",
            "ssh user@host",
            "user@host\nid",
            "user@host;id",
            "user@[::1]2200",
            "user@[fe80::1%]:2200",
            "user@fe80::1%12:2200",
            "user@node:0",
            "node:65536",
        ] {
            assert!(address(text).is_err());
        }
    }
}
