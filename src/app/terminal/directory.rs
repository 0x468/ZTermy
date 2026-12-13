//! Read OSC 7 from the SSH byte stream. The terminal parser handles the
//! display independently and doesn't expose this report through its events.

use std::sync::LazyLock;

use regex::bytes::Regex;
use russh_sftp::protocol::SftpString;

const PREFIX: &[u8] = b"\x1b]7;";
// A percent-encoded 4 KiB path plus the scheme and hostname.
const MAX_URI: usize = 3 * 4096 + 512;

#[derive(Default, PartialEq)]
pub(in crate::app) struct ShellDirectory(pub Option<SftpString>);

#[derive(Default)]
pub(super) struct Reports {
    matched: usize,
    uri: Vec<u8>,
    awaiting_st: bool,
}

impl Reports {
    // None means no report. An invalid report clears the previous destination.
    pub fn read(&mut self, host: &str, packet: &[u8]) -> Option<ShellDirectory> {
        // Skip ordinary output, including SGR-only color sequences. Keep the
        // possible introducer if ESC and ']' straddle an SSH packet boundary.
        static OSC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\]").unwrap());
        if self.matched == 0 && (!packet.contains(&b']') || !OSC.is_match(packet)) {
            self.matched = usize::from(packet.last() == Some(&0x1b));
            return None;
        }
        let mut last = None;
        for &byte in packet {
            if self.matched < PREFIX.len() {
                self.matched = if byte == PREFIX[self.matched] {
                    self.matched + 1
                } else {
                    usize::from(byte == 0x1b)
                };
                continue;
            }
            if self.awaiting_st {
                self.awaiting_st = false;
                if byte != b'\\' {
                    last = Some(ShellDirectory(None));
                    self.matched = match byte {
                        b']' => 2,
                        0x1b => 1,
                        _ => 0,
                    };
                    self.uri.clear();
                    continue;
                }
            } else {
                match byte {
                    0x1b => {
                        self.awaiting_st = true;
                        continue;
                    }
                    0x07 => {}
                    _ if !byte.is_ascii_control() && self.uri.len() < MAX_URI => {
                        self.uri.push(byte);
                        continue;
                    }
                    _ => self.uri.clear(),
                }
            }
            last = Some(ShellDirectory(directory(host, &self.uri)));
            self.uri.clear();
            self.matched = 0;
        }
        last
    }
}

fn directory(host: &str, uri: &[u8]) -> Option<SftpString> {
    let uri = uri.strip_prefix(b"file://")?;
    let slash = uri.iter().position(|b| *b == b'/')?;
    let (authority, path) = uri.split_at(slash);
    if !authority.is_empty() {
        let authority = std::str::from_utf8(authority).ok()?;
        let reported = authority
            .strip_prefix('[')
            .and_then(|name| name.strip_suffix(']'))
            .filter(|_| host.contains(':'))
            .unwrap_or(authority);
        if !host.eq_ignore_ascii_case(reported) {
            return None;
        }
    }
    let mut decoded = Vec::with_capacity(path.len());
    let mut bytes = path.iter().copied();
    while let Some(byte) = bytes.next() {
        match byte {
            b'%' => {
                let digits = [bytes.next()?, bytes.next()?];
                let mut octet = [0];
                hex::decode_to_slice(digits, &mut octet).ok()?;
                if octet[0].is_ascii_control() || octet[0] == b'/' {
                    return None;
                }
                decoded.push(octet[0]);
            }
            b'#' | b'?' => return None,
            _ => decoded.push(byte),
        }
    }
    Some(decoded.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_reports_keep_path_bytes_and_the_last_complete_directory() {
        let packet =
            b"\x1b[0m\x1b]0;title\x07\x1b]7;file://HOST/logs/%E6%96%87%20a;b%23%ff\x1b\\$ ";
        for split in 0..=packet.len() {
            let mut reports = Reports::default();
            let first = reports.read("host", &packet[..split]);
            let second = reports.read("host", &packet[split..]);
            let path = second.or(first).unwrap().0.unwrap();
            assert_eq!(path.as_bytes(), b"/logs/\xe6\x96\x87 a;b#\xff");
        }
        let mut reports = Reports::default();
        let latest = reports.read("::1", b"\x1b]7;file:///tmp\x07\x1b]7;file://[::1]/\x07");
        assert_eq!(latest.unwrap().0.unwrap().as_bytes(), b"/");
    }

    #[test]
    fn malformed_or_foreign_reports_revoke_the_jump_without_accepting_a_prefix() {
        for uri in [
            "file://other/tmp",
            "file://host:22/tmp",
            "file://user@host/tmp",
            "file://host",
            "file:///a?b",
            "file:///a#b",
            "file:///x%00",
            "file:///bad%2",
            "file:///x%2Fz",
            "file:///a%0a",
            "https://host/path",
        ] {
            let mut reports = Reports::default();
            let packet = format!("\x1b]7;file:///good\x07\x1b]7;{uri}\x07");
            assert!(
                reports.read("host", packet.as_bytes()).unwrap().0.is_none(),
                "{uri}"
            );
        }
    }

    #[test]
    fn interrupted_reports_resume_at_the_next_introducer() {
        let mut reports = Reports::default();
        for byte in b"\x1b]7;file:///unfinished\x1b" {
            assert!(reports.read("a", &[*byte]).is_none());
        }
        let packet = b"]7;file:///ok\x07";
        assert_eq!(
            reports.read("a", packet).unwrap().0.unwrap().as_bytes(),
            b"/ok"
        );
        for cancel in [0x18, 0x1a] {
            assert!(reports.read("a", b"\x1b]7;file:///cancel").is_none());
            assert!(reports.read("a", &[cancel, 7]).unwrap().0.is_none());
        }
        let oversized = format!("\x1b]7;file:///{}\x07", "x".repeat(MAX_URI));
        assert!(reports.read("a", oversized.as_bytes()).unwrap().0.is_none());
        assert!(reports.read("a", b"\x1b[32m]7;file:///fake\x07").is_none());
    }
}
