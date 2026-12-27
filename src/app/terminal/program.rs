//! OSC 7501 records belong to one live PTY, including across alternate screens.
use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::STANDARD_PAD_INDIFFERENT};

const RECORDS: usize = 64;
pub(super) const LIMIT: usize = 4096;
pub(super) const REPLY: &[u8] =
    b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Status {
    Idle,
    Working,
    Done,
    Error,
    Blocked,
    Permission,
    Question,
    Auth,
}

impl Status {
    pub fn result(self) -> bool {
        matches!(self, Self::Done | Self::Error)
    }

    pub fn waiting(self) -> bool {
        matches!(
            self,
            Self::Blocked | Self::Permission | Self::Question | Self::Auth
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct Program {
    pub id: Arc<str>,
    // Per PTY. A percentage change keeps the same request number.
    pub notice: u64,
    pub status: Status,
    pub progress: Option<u8>,
    pub app: Option<Arc<str>>,
    pub title: Option<Arc<str>>,
    pub message: Option<Arc<str>>,
}

#[derive(Default)]
pub(super) struct Programs {
    records: Vec<Arc<Program>>,
    next_notice: u64,
    published: StatusChange,
    changed: bool,
}

impl Programs {
    pub fn report(&mut self, payload: &[u8]) {
        let Some(fields) = Fields::parse(payload) else {
            return;
        };
        let id = fields.id.unwrap_or_default();
        if fields.state == "clear" {
            let count = self.records.len();
            self.records.retain(|program| !contains(id, &program.id));
            self.changed |= self.records.len() != count;
            return;
        }
        let status = match fields.state {
            "idle" => Status::Idle,
            "working" => Status::Working,
            "done" => Status::Done,
            "error" => Status::Error,
            "blocked" => match fields.kind {
                "permission" => Status::Permission,
                "question" => Status::Question,
                "auth" => Status::Auth,
                _ => Status::Blocked,
            },
            _ => return,
        };
        let progress = fields
            .progress
            .filter(|_| status.waiting() || status == Status::Working);
        let previous = self
            .records
            .iter()
            .position(|p| &*p.id == id)
            .map(|i| self.records.remove(i));
        let notice = if !status.waiting() && !status.result() {
            0
        } else if let Some(previous) = &previous
            && previous.status == status
            && previous.app.as_deref() == fields.app
            && previous.message == fields.message
            && previous.title == fields.title
        {
            previous.notice
        } else {
            self.next_notice += 1;
            self.next_notice
        };
        if self.records.len() == RECORDS {
            self.records.remove(0);
        }
        self.records.push(Arc::new(Program {
            id: previous.map_or_else(|| Arc::from(id), |p| p.id.clone()),
            notice,
            status,
            progress,
            app: fields.app.map(Arc::from),
            title: fields.title,
            message: fields.message,
        }));
        self.changed = true;
    }

    pub fn prompt(&mut self) {
        let before = self.records.len();
        self.records
            .retain(|p| p.status.result() || p.status == Status::Idle);
        self.changed |= self.records.len() != before;
    }

    pub fn reset(&mut self) {
        self.changed |= !self.records.is_empty();
        self.records.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    // Coalesce the packet before crossing to the UI. Ordinary output does no record lookup.
    pub fn take_change(&mut self) -> Option<StatusChange> {
        if !std::mem::take(&mut self.changed) {
            return None;
        }
        let selected = |result: bool| {
            let mut program = self
                .records
                .iter()
                .filter(|p| p.status != Status::Idle && p.status.result() == result)
                .max_by_key(|p| p.notice)?
                .clone();
            if program.app.is_none()
                && !program.id.is_empty()
                && let Some(parent) = self
                    .records
                    .iter()
                    .filter(|p| p.app.is_some() && contains(&p.id, &program.id))
                    .max_by_key(|p| p.id.len())
            {
                Arc::make_mut(&mut program).app.clone_from(&parent.app);
            }
            Some(program)
        };
        let change = StatusChange {
            live: selected(false),
            result: selected(true),
        };
        if change == self.published {
            return None;
        }
        self.published.clone_from(&change);
        Some(change)
    }
}

// A completed child must neither hide a pending question after reading
// nor become a new notification when a different child is cleared.
#[derive(Default, Clone, PartialEq, Eq)]
pub(in crate::app) struct StatusChange {
    pub live: Option<Arc<Program>>,
    pub result: Option<Arc<Program>>,
}

impl StatusChange {
    pub fn unread(&self, seen: u64) -> Option<&Program> {
        self.live
            .iter()
            .chain(self.result.iter())
            .filter(|p| p.notice > seen)
            .max_by_key(|p| p.notice)
            .map(Arc::as_ref)
    }
}

fn contains(parent: &str, id: &str) -> bool {
    parent.is_empty() || parent == id || id.strip_prefix(parent).is_some_and(|s| s.starts_with('/'))
}

#[derive(Default)]
struct Fields<'a> {
    state: &'a str,
    kind: &'a str,
    id: Option<&'a str>,
    app: Option<&'a str>,
    progress: Option<u8>,
    title: Option<Arc<str>>,
    message: Option<Arc<str>>,
}

impl<'a> Fields<'a> {
    fn parse(payload: &'a [u8]) -> Option<Self> {
        let mut fields = Self::default();
        for pair in payload.split(|&c| c == b':') {
            let Some(eq) = pair.iter().position(|&b| b == b'=') else {
                continue;
            };
            let key = pair[..eq].trim_ascii();
            let value = pair[eq + 1..].trim_ascii();
            if key.len() > 16 || key == b"app" && value.len() > 32 {
                return None;
            }
            // Discard a malformed id with its whole report. Skipping it
            // would turn a scoped clear into a reset of every program.
            if !matches!(key, b"id" | b"title" | b"msg")
                && !value
                    .iter()
                    .all(|&b| segment_byte(b) || matches!(b, b',' | b'/' | b'='))
            {
                continue;
            }
            let value = str::from_utf8(value).ok()?;
            match key {
                b"state" => fields.state = value,
                b"kind" => fields.kind = value,
                b"id" => {
                    if value.len() > 128
                        || value.split('/').enumerate().any(|(i, part)| {
                            i >= 8
                                || part.is_empty()
                                || part.len() > 32
                                || !part.bytes().all(segment_byte)
                        })
                    {
                        return None;
                    }
                    fields.id = Some(value);
                }
                b"app" => {
                    fields.app =
                        (!value.is_empty() && value.bytes().all(segment_byte)).then_some(value)
                }
                b"progress" => {
                    fields.progress = value
                        .parse::<u8>()
                        .ok()
                        .filter(|p| *p <= 100 && !value.starts_with('+'))
                }
                b"title" => fields.title = decode(value, 192)?,
                b"msg" => fields.message = decode(value, 2048)?,
                _ => {}
            }
        }
        Some(fields)
    }
}

fn segment_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-')
}

fn decode(value: &str, limit: usize) -> Option<Option<Arc<str>>> {
    if value.len() > limit.div_ceil(3) * 4 {
        return None;
    }
    let bytes = STANDARD_PAD_INDIFFERENT.decode(value).ok()?;
    if bytes.len() > limit {
        return None;
    }
    let mut text = String::from_utf8(bytes).ok()?;
    if text.contains(char::is_control) {
        return None;
    }
    text.retain(|c| {
        !matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    });
    Some((!text.trim().is_empty()).then(|| Arc::from(text.trim())))
}

#[cfg(test)]
mod tests;
