use std::collections::VecDeque;

use gpui_kit::{
    NavigationDirection::{self, Back, Forward},
    Pixels,
};
use russh_sftp::protocol::SftpString;

use super::Files;

const LIMIT: usize = 50;

pub(super) struct Selection {
    pub name: SftpString,
    pub top: Pixels,
}

struct Location {
    path: SftpString,
    selected: Option<Selection>,
}

#[derive(Default)]
pub(super) struct History {
    back: VecDeque<Location>,
    forward: Vec<Location>,
}

impl History {
    pub fn destination(&self, direction: NavigationDirection) -> Option<&SftpString> {
        let entry = match direction {
            Back => self.back.back(),
            Forward => self.forward.last(),
        };
        entry.map(|entry| &entry.path)
    }
}

impl Files {
    // A cancelled read must leave both destinations available for retry.
    pub(super) fn leave_directory(
        &mut self,
        destination: &SftpString,
        step: Option<NavigationDirection>,
    ) -> Option<Selection> {
        if step.is_none() && (self.sftp.is_none() || self.path == *destination) {
            return None;
        }
        let current = Location {
            path: self.path.clone(),
            selected: self.selected_row().map(|row| Selection {
                name: self.entries[self.entry_index(row)].name.clone(),
                top: self.navigation.list.row_top(row),
            }),
        };
        let History { back, forward } = &mut self.navigation.history;
        let next = match step {
            Some(Back) => {
                forward.push(current);
                back.pop_back()
            }
            Some(Forward) => {
                back.push_back(current);
                forward.pop()
            }
            None => {
                forward.clear();
                if back.len() == LIMIT {
                    back.pop_front();
                }
                back.push_back(current);
                None
            }
        };
        next.and_then(|location| location.selected)
    }
}
