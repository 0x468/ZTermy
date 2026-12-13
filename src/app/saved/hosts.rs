use std::ops::Range;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent},
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::profiles::Login;

use super::{
    SavedConnections, SavedList,
    rows::{login_button, login_row},
};
use crate::app::{NewTab, pane::Purpose};

pub(in crate::app) struct OpenHost(pub Login, pub Purpose);

pub(in crate::app) struct Hosts {
    saved: Entity<SavedConnections>,
    list: SavedList,
    selected: Option<Login>,
    row: FocusHandle,
    create: FocusHandle,
}

impl EventEmitter<OpenHost> for Hosts {}

impl Focusable for Hosts {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.list.has_entries() {
            self.list.field.focus_handle(cx)
        } else {
            self.create.clone()
        }
    }
}

impl Hosts {
    pub fn new(
        saved: Entity<SavedConnections>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = SavedList::bind(&saved, window, cx, |hosts| &mut hosts.list);
        cx.subscribe(&list.field, |hosts, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                hosts.list.search(cx);
                hosts.selected = None;
                cx.notify();
            }
        })
        .detach();
        Self {
            saved,
            list,
            selected: None,
            row: cx.focus_handle(),
            create: cx.focus_handle(),
        }
    }

    fn selected_row(&self) -> Option<usize> {
        self.list.position(self.selected.as_ref()?)
    }

    fn key(
        &mut self,
        row: Option<usize>,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.list.len() == 0
            || (row.is_none()
                && (!self.list.filter_focused(window, cx)
                    || self.list.field.read(cx).is_composing()))
        {
            return;
        }
        let key = &event.keystroke;
        let focused = self.row.is_focused(window);
        let index = if focused {
            let Some(selected) = self.selected_row() else {
                return;
            };
            Some(selected)
        } else {
            row
        };
        if key.key == "enter" {
            let purpose = match key.modifiers {
                m if m == Modifiers::alt() => Purpose::Sftp,
                m if m == Modifiers::default() && (row.is_none() || focused) => Purpose::Terminal,
                _ => return,
            };
            if !event.is_held && !self.saved.read(cx).busy {
                cx.emit(OpenHost(self.list.row(index.unwrap_or(0)).clone(), purpose));
            }
        } else if index == Some(0) && key.key == "up" && key.modifiers == Modifiers::default() {
            self.list.focus_filter(window, cx);
        } else {
            let next = match index {
                Some(i) => self.list.rows.target(key, i, self.list.len(), |_| true),
                None if key.key == "down" && key.modifiers == Modifiers::default() => Some(0),
                None => None,
            };
            let Some(next) = next else { return };
            self.selected = Some(self.list.row(next).clone());
            self.list.rows.reveal(next);
            window.focus(&self.row, cx);
            cx.notify();
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<Div> {
        let busy = self.saved.read(cx).busy;
        range
            .map(|index| {
                let entry = self.list.row(index);
                let selected = self
                    .selected
                    .as_ref()
                    .is_some_and(|login| login.same_account(entry));
                let title = entry.display_title();
                let files_label = format!("SFTP · {title}");
                let ssh = login_button(index, entry, title, false, cx)
                    .when(selected, |button| button.track_focus(&self.row))
                    .disabled(busy)
                    .on_click(cx.listener(move |hosts, _, _, cx| {
                        cx.emit(OpenHost(hosts.list.row(index).clone(), Purpose::Terminal));
                    }));
                let sftp = Button::new(("host-files", index))
                    .ghost()
                    .small()
                    .flex_shrink_0()
                    .icon(IconName::Folder)
                    .accessibility_label(files_label)
                    .tooltip("SFTP · Alt+Enter")
                    .disabled(busy)
                    .on_click(cx.listener(move |hosts, _, _, cx| {
                        cx.emit(OpenHost(hosts.list.row(index).clone(), Purpose::Sftp));
                    }));
                login_row()
                    .capture_key_down(cx.listener(move |hosts, event, window, cx| {
                        hosts.key(Some(index), event, window, cx)
                    }))
                    .child(div().flex_1().min_w_0().child(ssh))
                    .child(sftp)
            })
            .collect()
    }
}

impl Render for Hosts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div().size_full().flex().flex_col().overflow_hidden();
        if !self.list.has_entries() {
            return body
                .items_center()
                .justify_center()
                .gap_1()
                .when_some(self.saved.read(cx).error.clone(), |body, error| {
                    body.child(
                        Button::new("reload-hosts")
                            .ghost()
                            .small()
                            .label("重新读取")
                            .tooltip(error)
                            .on_click(cx.listener(|hosts, _, _, cx| {
                                hosts.saved.update(cx, |saved, cx| saved.refresh(cx))
                            })),
                    )
                })
                .child(
                    Button::new("create-host")
                        .small()
                        .track_focus(&self.create)
                        .label("新建连接")
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(NewTab), cx)),
                );
        }
        let body = body.child(
            div()
                .flex_shrink_0()
                .px_2()
                .py_1()
                .capture_key_down(
                    cx.listener(|hosts, event, window, cx| hosts.key(None, event, window, cx)),
                )
                .child(
                    Input::new(&self.list.field)
                        .small()
                        .aria_label("筛选主机")
                        .prefix(Icon::new(IconName::Search).small())
                        .cleanable(true),
                ),
        );
        let count = self.list.len();
        if count == 0 {
            return body.child(
                LiveRegion::new("hosts-empty", "没有匹配的连接")
                    .mx_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            );
        }
        let hosts = cx.entity();
        body.child(
            self.list
                .rows
                .view(
                    uniform_list(
                        "dock-hosts",
                        count,
                        cx.processor(|hosts, range, _, cx| hosts.rows(range, cx)),
                    ),
                    &self.row,
                    move |cx| hosts.read(cx).selected_row(),
                )
                .on_key_down(cx.listener(|hosts, event, window, cx| {
                    if hosts.list.rows.focus.is_focused(window)
                        && let Some(index) = hosts.selected_row()
                    {
                        hosts.key(Some(index), event, window, cx);
                    }
                }))
                .w_full()
                .min_h_0()
                .flex_1(),
        )
    }
}
