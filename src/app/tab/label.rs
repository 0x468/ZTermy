use gpui_kit::{App, SharedString};

use super::{SessionTab, TabContent, TabIdentity, Workspace};

impl Workspace {
    fn reserved_numbers(&self, source: &Option<SharedString>) -> impl Iterator<Item = usize> {
        // Keep the old number reserved until the replacement shell is ready.
        self.tabs
            .iter()
            .flat_map(|tab| &tab.sessions)
            .flat_map(|tab| std::iter::once(&tab.identity).chain(&tab.connecting))
            .filter(move |id| &id.source == source)
            .map(|id| id.number)
    }

    pub(super) fn next_identity(&self, source: Option<SharedString>) -> TabIdentity {
        let number = self.reserved_numbers(&source).max().unwrap_or(0) + 1;
        TabIdentity { source, number }
    }

    pub(in crate::app) fn assign_numbers(&self, incoming: &mut [SessionTab]) {
        for index in 0..incoming.len() {
            let id = &incoming[index].identity;
            let mut highest = 0;
            let mut collision = false;
            for used in self.reserved_numbers(&id.source) {
                highest = highest.max(used);
                collision |= used == id.number;
            }
            if collision {
                // A replacement must not take a later pane's original number.
                let highest = incoming
                    .iter()
                    .filter(|s| s.identity.source == id.source)
                    .map(|s| s.identity.number)
                    .fold(highest, usize::max);
                incoming[index].identity.number = highest + 1;
            }
        }
    }
}

fn numbered(text: &SharedString, number: Option<usize>) -> SharedString {
    match number {
        Some(n) => format!("{text} · {n}").into(),
        None => text.clone(),
    }
}

impl SessionTab {
    fn current(&self) -> &TabIdentity {
        self.connecting.as_ref().unwrap_or(&self.identity)
    }

    pub fn source(&self) -> Option<&SharedString> {
        self.current().source.as_ref()
    }

    pub fn source_number(&self) -> Option<usize> {
        let number = self.current().number;
        (number > 1).then_some(number)
    }

    pub fn number(&self) -> Option<usize> {
        self.source_number().filter(|_| self.custom_name.is_none())
    }

    pub fn source_title(&self) -> SharedString {
        numbered(&self.default_name(), self.source_number())
    }

    pub fn default_name(&self) -> SharedString {
        self.source().cloned().unwrap_or_else(|| "新建连接".into())
    }

    pub fn name(&self) -> SharedString {
        self.custom_name
            .clone()
            .unwrap_or_else(|| self.default_name())
    }

    pub fn caption(&self, cx: &App) -> SharedString {
        let name = self.name();
        if let TabContent::Ssh(pane) = &self.content
            && pane.read(cx).awaiting_identity()
        {
            format!("待确认 · {name}").into()
        } else {
            name
        }
    }

    pub fn numbered(&self, caption: &SharedString) -> SharedString {
        numbered(caption, self.number())
    }

    pub fn details(&self, mut text: SharedString, separator: &str, cx: &App) -> SharedString {
        if self.custom_name.is_some() && self.source().is_some() {
            text = format!("{text}{separator}{}", self.source_title()).into();
        }
        if let Some(reason) = self.end_reason(cx) {
            text = format!("{text}{separator}{reason}").into();
        }
        text
    }
}
