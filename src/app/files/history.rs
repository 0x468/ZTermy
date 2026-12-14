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

    // Going up is a new visit. Borrow only the offset from the last visit to this parent.
    pub(super) fn parent_row_top(&self, parent: &SftpString, child: &SftpString) -> Option<Pixels> {
        let visit = self.back.iter().rev().find(|visit| &visit.path == parent)?;
        let row = visit.selected.as_ref()?;
        (&row.name == child).then_some(row.top)
    }

    pub(super) fn renamed(
        &mut self,
        parent: &SftpString,
        before: &SftpString,
        after: &SftpString,
        directory: bool,
    ) {
        let subtree = directory.then(|| parent.join(before));
        for location in self.back.iter_mut().chain(&mut self.forward) {
            if &location.path == parent
                && let Some(row) = &mut location.selected
                && &row.name == before
            {
                row.name.clone_from(after);
            } else if let Some(root) = &subtree
                && let Some(tail) = location.path.as_bytes().strip_prefix(root.as_bytes())
                && (tail.is_empty() || tail.starts_with(b"/"))
            {
                let mut path = parent.join(after);
                path.push_str(tail);
                location.path = path;
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::px;

    fn location(path: &[u8]) -> Location {
        Location {
            path: path.into(),
            selected: Some(Selection {
                name: "logs".into(),
                top: px(64.),
            }),
        }
    }

    #[test]
    fn directory_rename_retargets_both_stacks_at_component_boundaries() {
        let mut history = History {
            back: [location(b"/"), location(b"/logs")].into(),
            forward: vec![location(b"/logs-old"), location(b"/logs/\xff/day")],
        };
        history.renamed(&"/".into(), &"logs".into(), &"archive".into(), true);

        assert_eq!(history.destination(Back).unwrap().as_bytes(), b"/archive");
        assert_eq!(
            history.destination(Forward).unwrap().as_bytes(),
            b"/archive/\xff/day"
        );
        assert_eq!(history.forward[0].path.as_bytes(), b"/logs-old");
        let row = history.back[0].selected.as_ref().unwrap();
        assert_eq!(row.name.as_bytes(), b"archive");
        assert_eq!(row.top, px(64.));
        let child = history.back[1].selected.as_ref().unwrap();
        assert_eq!(child.name.as_bytes(), b"logs");
    }

    #[test]
    fn file_rename_preserves_history_of_a_previous_directory_at_that_path() {
        let mut history = History {
            back: [location(b"/tmp/logs")].into(),
            forward: vec![location(b"/tmp")],
        };
        history.renamed(&"/tmp".into(), &"logs".into(), &"report".into(), false);
        assert_eq!(history.destination(Back).unwrap().as_bytes(), b"/tmp/logs");
        let row = history.forward[0].selected.as_ref().unwrap();
        assert_eq!(row.name.as_bytes(), b"report");
    }
}
