use std::cell::{Cell, OnceCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Selectable, Sizable,
        button::{Button, ButtonGroup},
        command::CommandState,
        kbd::Kbd,
    },
    *,
};

use super::PaneMap;
use crate::app::{QuickConnect, SwitchTab, Workspace, saved::QuickHosts};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Tabs,
    Hosts,
}

pub(super) struct Picker {
    pub(super) owner: Entity<Workspace>,
    pub(super) positions: OnceCell<HashMap<EntityId, PaneMap>>,
    pub(super) filtered: Cell<bool>,
    mode: Cell<Mode>,
    pub(super) tabs: Entity<CommandState>,
    hosts: OnceCell<Entity<QuickHosts>>,
}

impl Picker {
    pub(super) fn new(
        owner: Entity<Workspace>,
        mode: Mode,
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<Self> {
        Rc::new(Self {
            owner,
            positions: OnceCell::new(),
            filtered: Cell::new(false),
            mode: Cell::new(mode),
            tabs: cx.new(|cx| CommandState::new(window, cx)),
            hosts: OnceCell::new(),
        })
    }

    pub(super) fn hosts(&self) -> Option<Entity<QuickHosts>> {
        (self.mode.get() == Mode::Hosts).then(|| self.hosts.get().unwrap().clone())
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        match self.mode.get() {
            Mode::Tabs => {
                if let Some(hosts) = self.hosts.get() {
                    let query = hosts.read(cx).query(cx);
                    self.tabs
                        .update(cx, |state, cx| state.set_query(query, window, cx));
                }
                window.focus(&self.tabs.focus_handle(cx), cx);
            }
            Mode::Hosts => {
                let query = self.tabs.read(cx).query(cx);
                let hosts = self
                    .hosts
                    .get_or_init(|| cx.new(|cx| QuickHosts::new(self.owner.clone(), window, cx)));
                hosts.update(cx, |hosts, cx| hosts.focus(query, window, cx));
            }
        }
    }

    fn switch(&self, mode: Mode, window: &mut Window, cx: &mut App) {
        if self.mode.replace(mode) != mode {
            self.focus(window, cx);
            window.refresh();
        }
    }

    pub(super) fn header(self: &Rc<Self>, cx: &App) -> Div {
        let tabs = self.clone();
        let hosts = self.clone();
        let options = [
            (
                Mode::Tabs,
                "标签页",
                IconName::PanelsTopLeft,
                "切换标签页 · Ctrl+Shift+P",
            ),
            (
                Mode::Hosts,
                "主机",
                IconName::Server,
                "连接主机 · Ctrl+Shift+H",
            ),
        ];
        let choose = ButtonGroup::new("picker-mode")
            .small()
            .children(options.map(|(mode, label, icon, tooltip)| {
                let picker = self.clone();
                Button::new(label)
                    .label(label)
                    .icon(icon)
                    .tooltip(tooltip)
                    .tab_stop(false)
                    .selected(self.mode.get() == mode)
                    .capture_any_mouse_down(|_, window, _| window.prevent_default())
                    .on_click(move |_, window, cx| picker.switch(mode, window, cx))
            }));
        let mut header = div()
            .flex()
            .items_center()
            .justify_between()
            .px_3()
            .pt_2()
            .pb_1()
            .child(choose);
        if self.mode.get() == Mode::Hosts {
            header = header.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(Kbd::label("Enter"))
                    .child("SSH")
                    .child(div().ml_1().child(Kbd::label("Alt+Enter")))
                    .child("SFTP"),
            );
        }
        div()
            .flex()
            .flex_col()
            .key_context("SessionPicker")
            .on_action(move |_: &SwitchTab, window, cx| tabs.switch(Mode::Tabs, window, cx))
            .on_action(move |_: &QuickConnect, window, cx| hosts.switch(Mode::Hosts, window, cx))
            .child(header)
    }
}
