use std::net::Ipv6Addr;
use ztermy::ssh::forward::{Kind, Rule, Target};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Local,
    Remote,
    Dynamic,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "本地",
            Self::Remote => "远程",
            Self::Dynamic => "动态",
        }
    }

    pub fn from_kind(kind: &Kind) -> Self {
        match kind {
            Kind::Local(_) => Self::Local,
            Kind::Remote(_) => Self::Remote,
            Kind::Dynamic => Self::Dynamic,
        }
    }

    pub fn rule(self, listen: &str, host: &str, target_port: &str) -> Result<Rule, &'static str> {
        let port = match listen.trim() {
            "" => 0,
            value => number(value).ok_or("监听端口需为 1–65535，留空自动分配")?,
        };
        if self == Self::Dynamic {
            return Ok(Rule {
                port,
                kind: Kind::Dynamic,
            });
        }
        let host = host.trim();
        let host = if host.contains([':', '[', ']']) {
            let literal = host
                .strip_prefix('[')
                .and_then(|v| v.strip_suffix(']'))
                .unwrap_or(host);
            literal
                .parse::<Ipv6Addr>()
                .map_err(|_| "请将目标主机和端口分开填写")?
                .to_string()
        } else {
            if host.is_empty()
                || host.contains(['/', '\\'])
                || host.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Err("请输入目标主机名或 IP 地址");
            }
            host.to_owned()
        };
        let target = Target {
            host,
            port: number(target_port.trim()).ok_or("目标端口需为 1–65535")?,
        };
        Ok(Rule {
            port,
            kind: if self == Self::Remote {
                Kind::Remote(target)
            } else {
                Kind::Local(target)
            },
        })
    }
}

fn number(value: &str) -> Option<u16> {
    value
        .parse()
        .ok()
        .filter(|port| *port != 0 && !value.starts_with('+'))
}

pub(super) fn destination(kind: &Kind) -> String {
    match kind {
        Kind::Dynamic => "SOCKS5".into(),
        Kind::Local(target) | Kind::Remote(target) if target.host.contains(':') => {
            format!("[{}]:{}", target.host, target.port)
        }
        Kind::Local(target) | Kind::Remote(target) => format!("{}:{}", target.host, target.port),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_direction_keeps_the_target_out_of_dynamic_rules() {
        let local = Mode::Local.rule("", "[::1]", "5432").unwrap();
        assert_eq!(local.port, 0);
        assert_eq!(destination(&local.kind), "[::1]:5432");
        let remote = Mode::Remote.rule("8080", "::1", "5432").unwrap();
        assert_eq!(
            remote.kind,
            Kind::Remote(Target {
                host: "::1".into(),
                port: 5432
            })
        );
        assert_eq!(
            Mode::Dynamic.rule("1080", "not valid", "").unwrap(),
            Rule {
                port: 1080,
                kind: Kind::Dynamic
            }
        );
    }

    #[test]
    fn a_mistyped_listener_does_not_allocate_an_unexpected_port() {
        for input in ["0", "65536", "+22", "8O"] {
            assert!(Mode::Dynamic.rule(input, "", "").is_err());
        }
        assert!(Mode::Local.rule("", "localhost:5432", "80").is_err());
        assert!(Mode::Remote.rule("", "localhost", "0").is_err());
    }
}
