//! Read OSC reports once, on the transport thread. Keep byte offsets for
//! path attribution and terminal replies even across packet boundaries.
use std::sync::LazyLock;

use bytes::Bytes;
use regex::bytes::Regex;
use russh_sftp::protocol::SftpString;

use super::{
    Output,
    directory::{directory, windows_path},
    program::{LIMIT, Programs},
};

// A percent-encoded 4 KiB path plus the scheme and hostname.
pub(super) const MAX_URI: usize = 3 * 4096 + 512;

#[derive(Debug, PartialEq)]
pub(super) enum Change {
    Directory(usize, Option<SftpString>),
    Query(usize),
}

#[derive(Default)]
enum Scan {
    #[default]
    Text,
    Escape,
    Body,
    End,
}

#[derive(Default)]
pub(super) struct Reports {
    local: bool,
    scan: Scan,
    body: Vec<u8>,
    programs: Programs,
}

impl Reports {
    pub fn local() -> Self {
        Self {
            local: true,
            ..Self::default()
        }
    }

    pub fn packet(&mut self, host: &str, bytes: Bytes) -> Output {
        let changes = self.read(host, &bytes);
        let status = self.programs.take_change();
        if changes.is_empty() && status.is_none() {
            Output::Data(bytes)
        } else {
            Output::Reported(bytes, changes, status)
        }
    }

    pub fn read(&mut self, host: &str, packet: &[u8]) -> Vec<Change> {
        // Literal searches can skip coloured logs in bulk. A reset before
        // the next OSC matters only if a program has actually reported.
        static OSC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\]").unwrap());
        static RIS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1bc").unwrap());
        let mut changes = Vec::new();
        let mut offset = 0;
        while offset < packet.len() {
            let byte = packet[offset];
            offset += 1;
            match self.scan {
                Scan::Text => {
                    let rest = &packet[offset - 1..];
                    let next = OSC.find(rest);
                    if !self.programs.is_empty()
                        && RIS.is_match(&rest[..next.map_or(rest.len(), |m| m.start())])
                    {
                        self.programs.reset();
                    }
                    let Some(found) = next else {
                        if rest.ends_with(b"\x1b") {
                            self.scan = Scan::Escape;
                        }
                        break;
                    };
                    offset += found.end() - 1;
                    self.scan = Scan::Body;
                }
                Scan::Escape => self.escape(byte),
                Scan::End => {
                    if byte == b'\\' {
                        self.finish(host, offset, 2, &mut changes);
                    } else {
                        self.cancel(offset, &mut changes);
                        self.escape(byte);
                    }
                }
                Scan::Body => match byte {
                    0x1b => self.scan = Scan::End,
                    7 => self.finish(host, offset, 1, &mut changes),
                    _ if byte.is_ascii_control() && byte != b'\t' => {
                        self.cancel(offset, &mut changes)
                    }
                    _ => {
                        self.body.push(byte);
                        if self.body.len() <= 5 && !self.recognized()
                            || self.body.len() > LIMIT
                                && !(self.body.starts_with(b"7;") && self.body.len() <= MAX_URI + 2)
                        {
                            self.cancel(offset, &mut changes);
                        }
                    }
                },
            }
        }
        changes
    }

    fn recognized(&self) -> bool {
        let matches =
            |prefix: &[u8]| prefix.starts_with(&self.body) || self.body.starts_with(prefix);
        matches(b"7;") || matches(b"7501;") || matches(b"133;A") || (self.local && matches(b"9;9;"))
    }

    fn escape(&mut self, byte: u8) {
        self.scan = match byte {
            b']' => Scan::Body,
            0x1b => Scan::Escape,
            b'c' => {
                self.programs.reset();
                Scan::Text
            }
            _ => Scan::Text,
        };
    }

    fn cancel(&mut self, end: usize, changes: &mut Vec<Change>) {
        if self.body.starts_with(b"7;") || self.body.starts_with(b"9;9;") {
            changes.push(Change::Directory(end, None));
        }
        self.body.clear();
        self.scan = Scan::Text;
    }

    fn finish(&mut self, host: &str, end: usize, st: usize, changes: &mut Vec<Change>) {
        if let Some(uri) = self.body.strip_prefix(b"7;") {
            changes.push(Change::Directory(end, directory(host, uri, self.local)));
        } else if let Some(path) = self.body.strip_prefix(b"9;9;") {
            changes.push(Change::Directory(end, windows_path(path)));
        } else if let Some(payload) = self.body.strip_prefix(b"7501;") {
            if payload == b"?" {
                changes.push(Change::Query(end));
            } else if self.body.len() + 2 + st <= LIMIT {
                self.programs.report(payload);
            }
        } else if self.body == b"133;A" || self.body.starts_with(b"133;A;") {
            self.programs.prompt();
        }
        self.body.clear();
        self.scan = Scan::Text;
    }
}
