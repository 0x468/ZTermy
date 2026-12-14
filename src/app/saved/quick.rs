use std::{ops::Range, rc::Rc};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        live_region::LiveRegion,
        scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode},
    },
    *,
};

use super::{
    HostAction, OpenHost, SavedConnections,
    access::Access,
    catalog::Directory,
    rows::{ROW_HEIGHT, login_button},
};
use crate::app::{Workspace, pane::Purpose};

pub(in crate::app) struct QuickHosts {
    workspace: Entity<Workspace>,
    field: Entity<InputState>,
    entries: Rc<Directory>,
    access: Rc<Access>,
    order: Vec<usize>,
    filtered: Option<Vec<usize>>,
    selected: usize,
    scroll: UniformListScrollHandle,
}

impl QuickHosts {
    pub(in crate::app) fn new(
        workspace: Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("搜索主机、分组或 #标签"));
        cx.subscribe(&field, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter(cx);
            }
        })
        .detach();
        let saved = workspace.read(cx).shared.saved.clone();
        // Freeze the displayed order for this invocation. A background login can
        // update recents between mouse down and mouse up. Allow the initial load.
        cx.observe(&saved, |this, saved, cx| {
            if this.entries.is_empty() {
                this.reload(&saved, cx);
            }
        })
        .detach();
        let SavedConnections {
            entries, access, ..
        } = saved.read(cx);
        let order = entries.quick_order(access);
        Self {
            workspace,
            field,
            entries: entries.clone(),
            access: access.clone(),
            filtered: None,
            order,
            selected: 0,
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub(in crate::app) fn query(&self, cx: &App) -> SharedString {
        self.field.read(cx).value()
    }

    pub(in crate::app) fn focus(
        &mut self,
        query: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.query(cx) != query {
            self.field
                .update(cx, |field, cx| field.set_value(query, window, cx));
            self.filter(cx);
        }
        window.focus(&self.field.focus_handle(cx), cx);
    }

    fn matches(&self) -> &[usize] {
        self.filtered.as_deref().unwrap_or(&self.order)
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let query = self.query(cx);
        self.filtered =
            (!query.trim().is_empty()).then(|| self.entries.quick_matches(&self.order, &query));
        self.selected = 0;
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    fn reload(&mut self, saved: &Entity<SavedConnections>, cx: &mut Context<Self>) {
        let saved = saved.read(cx);
        self.entries = saved.entries.clone();
        self.access = saved.access.clone();
        self.order = self.entries.quick_order(&self.access);
        self.filter(cx);
    }

    fn open(
        &mut self,
        index: usize,
        purpose: Purpose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = self.workspace.read(cx).shared.saved.clone();
        let current = saved.read(cx);
        let login = &self.entries[index];
        if !Rc::ptr_eq(&current.entries, &self.entries) && current.account(login) != Some(login) {
            self.reload(&saved, cx);
            window.focus(&self.field.focus_handle(cx), cx);
            window.push_notification("连接已变更，请重新选择", cx);
            return;
        }
        let request = OpenHost(login.clone(), HostAction::Connect(purpose));
        window.close_dialog(cx);
        self.workspace.update(cx, |workspace, cx| {
            workspace.open_host(&request, window, cx)
        });
    }

    fn confirm(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        let Some(&index) = self.matches().get(self.selected) else {
            return;
        };
        // After wheel scrolling, reveal a hidden target before connecting.
        let top = self.scroll.offset().y + ROW_HEIGHT * self.selected;
        let height = self.scroll.viewport_bounds().size.height;
        if top < px(0.) || (height > px(0.) && top + ROW_HEIGHT > height) {
            self.scroll
                .scroll_to_item(self.selected, ScrollStrategy::Nearest);
            cx.notify();
        } else {
            self.open(index, purpose, window, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.field.read(cx);
        if field.is_composing() || !self.field.focus_handle(cx).is_focused(window) {
            return;
        }
        let key = &event.keystroke;
        let count = self.matches().len();
        if key.key == "enter" && key.modifiers == Modifiers::alt() {
            if !event.is_held {
                self.confirm(Purpose::Sftp, window, cx);
            }
        } else if count > 0 && key.modifiers == Modifiers::default() {
            self.selected = match key.key.as_str() {
                "down" => (self.selected + 1) % count,
                "up" => (self.selected + count - 1) % count,
                _ => return,
            };
            self.scroll
                .scroll_to_item(self.selected, ScrollStrategy::Nearest);
            cx.notify();
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        range
            .map(|row| {
                let index = self.matches()[row];
                let login = &self.entries[index];
                let title = login.display_title();
                let ssh = login_button(
                    index,
                    login,
                    title.clone(),
                    row == self.selected,
                    self.access.pinned.contains(&login.endpoint),
                    cx,
                )
                .tab_stop(false)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open(index, Purpose::Terminal, window, cx)
                }));
                let sftp = Button::new(("quick-sftp", index))
                    .ghost()
                    .small()
                    .tab_stop(false)
                    .icon(IconName::Folder)
                    .accessibility_label(format!("SFTP · {title}"))
                    .tooltip("打开 SFTP · Alt+Enter")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open(index, Purpose::Sftp, window, cx)
                    }));
                div()
                    .id(("quick-host", index))
                    .flex()
                    .items_center()
                    .w_full()
                    .h(ROW_HEIGHT)
                    .gap_1()
                    .pl_1()
                    .pr_4()
                    .child(div().flex_1().min_w_0().child(ssh))
                    .child(sftp)
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for QuickHosts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.matches().len();
        let body = div()
            .flex()
            .flex_col()
            .capture_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|this, _: &base::actions::Cancel, window, cx| {
                if this.query(cx).is_empty() {
                    cx.propagate();
                } else if !this.field.read(cx).is_composing() {
                    this.field.update(cx, |input, cx| input.clean(window, cx));
                }
            }))
            .child(
                div()
                    .on_action(
                        cx.listener(|this, action: &base::actions::Confirm, window, cx| {
                            if !action.secondary && !this.field.read(cx).is_composing() {
                                this.confirm(Purpose::Terminal, window, cx);
                            }
                        }),
                    )
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Input::new(&self.field)
                            .aria_label("搜索已保存主机")
                            .large()
                            .appearance(false)
                            .cleanable(true)
                            .prefix(Icon::new(IconName::Search).small()),
                    ),
            );
        if count == 0 {
            let saved = self.workspace.read(cx).shared.saved.clone();
            if self.entries.is_empty()
                && let Some(error) = saved.read(cx).error.clone()
            {
                return body.child(
                    div().flex().justify_center().py_3().child(
                        Button::new("retry-quick-hosts")
                            .small()
                            .label("重新读取")
                            .tooltip(error)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                saved.update(cx, |saved, cx| saved.refresh(cx));
                                window.focus(&this.field.focus_handle(cx), cx);
                            })),
                    ),
                );
            }
            let empty = if self.entries.is_empty() {
                "尚未保存主机"
            } else {
                "没有匹配的主机"
            };
            return body.child(
                LiveRegion::new("no-matching-hosts", empty)
                    .w_full()
                    .py_4()
                    .text_sm()
                    .text_center()
                    .text_color(cx.theme().muted_foreground),
            );
        }
        let rows = ((window.viewport_size().height - px(220.)) / ROW_HEIGHT)
            .floor()
            .clamp(1., 7.) as usize;
        body.child(
            div()
                .id("quick-host-results")
                .role(Role::List)
                .aria_label("匹配的主机")
                .relative()
                .my_1()
                .h(ROW_HEIGHT * rows.min(count))
                .child(
                    uniform_list(
                        "quick-hosts",
                        count,
                        cx.processor(|this, range, _, cx| this.rows(range, cx)),
                    )
                    .track_scroll(&self.scroll)
                    .size_full(),
                )
                .child(Scrollbar::vertical(&self.scroll).mode(ScrollbarMode::Always)),
        )
    }
}
