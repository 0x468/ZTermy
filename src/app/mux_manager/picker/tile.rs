use ztermy::ssh::mux::layout::{Axis, Cell, Layout};

use super::super::menu::Subject;
use super::*;

impl Tile<'_> {
    fn button(
        &self,
        pane: Option<&PaneInfo>,
        focus: u32,
        thumbnail: bool,
        cx: &Context<Manager>,
    ) -> Button {
        let session = self.row.info.id;
        let name = &self.row.info.name;
        let index = self.view.index;
        let window_id = self.view.id;
        let action = self.action(focus);
        let (id, handle, label) = match pane {
            Some(pane) => (
                ("mux-pane", pane.id as usize),
                self.focus(pane),
                format!("{action}窗格 {name} {index}.{}", pane.index),
            ),
            None => (
                ("mux-window", window_id as usize),
                self.window_focus(),
                format!("{action}窗口 {name} {index}"),
            ),
        };
        let tooltip = match pane {
            Some(pane) => format!("{label} · {} · {}", self.view.name, pane.command),
            None => format!("{label} · {}", self.view.name),
        };
        let button = Button::new(id)
            .ghost()
            .small()
            .size_full()
            .min_w_0()
            .when(
                !thumbnail && handle.is_some_and(|handle| handle.is_focused(self.window)),
                |button| button.bg(cx.theme().primary.opacity(0.12)),
            )
            .disabled(handle.is_none() || !self.manager.ready())
            .accessibility_label(label)
            .tooltip(tooltip);
        let Some(handle) = handle.cloned() else {
            return button;
        };
        button.track_focus(&handle).on_click(cx.listener(
            move |manager, event: &ClickEvent, window, cx| {
                if thumbnail || event.click_count() == 2 || event.is_keyboard() {
                    manager.send(
                        Operation::Visit {
                            session,
                            target: Selection::Window(window_id, focus),
                            destination: Destination::Here,
                        },
                        cx,
                    );
                } else {
                    window.focus(&handle, cx);
                    cx.notify();
                }
            },
        ))
    }

    fn visible(&self, id: u32) -> bool {
        self.local.is_some_and(|local| local.visible.contains(&id))
    }

    fn active(&self, id: u32) -> bool {
        self.local.is_some_and(|local| local.active == Some(id))
    }

    fn action(&self, id: u32) -> &'static str {
        if !self.row.writable() {
            ""
        } else if self.visible(id) {
            "切换"
        } else if self.local.is_some() {
            "恢复"
        } else {
            "打开"
        }
    }

    fn body(&self, content: Div, subject: Subject, label: String, cx: &Context<Manager>) -> Div {
        let row = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap_1();
        if self.row.writable() && self.manager.ready() {
            row.child(subject.context(content, cx))
                .child(subject.button(label, cx))
        } else {
            row.child(content)
        }
    }

    pub(super) fn line(&self, pane: &PaneInfo, cx: &Context<Manager>) -> Div {
        let theme = cx.theme();
        let active = self.active(pane.id);
        let status = if active {
            "当前"
        } else if self.visible(pane.id) {
            "已打开"
        } else if self.local.is_some() {
            "已隐藏"
        } else {
            ""
        };
        let index = format!("{}.{}", self.view.index, pane.index);
        let columns = div()
            .flex()
            .items_center()
            .w_full()
            .gap_2()
            .text_sm()
            .child(div().w(px(50.)).child(index.clone()))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(self.view.name.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_color(theme.muted_foreground)
                    .child(pane.command.clone()),
            )
            .child(div().flex_none().text_xs().child(status));
        let content = div().flex_1().min_w_0().h_full().child(
            self.button(Some(pane), pane.id, false, cx)
                .when(active, |b| b.text_color(theme.primary))
                .child(columns),
        );
        let subject = Subject::new(&self.row.info, Selection::Pane(pane.id));
        div()
            .flex_none()
            .flex()
            .px_2()
            .py(px(1.))
            .h(px(LINE_HEIGHT))
            .when(active, |row| row.bg(theme.primary.opacity(0.06)))
            .child(self.body(
                content,
                subject,
                format!("管理窗格 {} {index}", self.row.info.name),
                cx,
            ))
    }

    pub(super) fn map(&self, cx: &Context<Manager>) -> Div {
        let view = self.view;
        let visible = view.panes.iter().filter(|pane| self.visible(pane.id));
        let open = visible.clone().count();
        let target = visible
            .max_by_key(|pane| (self.active(pane.id), pane.id == view.focused))
            .map_or(view.focused, |pane| pane.id);
        let status = if self.local.is_none() {
            format!("{} 个窗格", view.panes.len())
        } else if open == 0 {
            format!("已隐藏 · {} 个窗格", view.panes.len())
        } else if open == view.panes.len() {
            format!("已打开 · {open} 个窗格")
        } else {
            format!("已打开 {open}/{} 个窗格", view.panes.len())
        };
        let theme = cx.theme();
        let active = self.active(target);
        // Layout order and pane indices diverge after a tmux rotation.
        let panes = view.panes.iter().map(|pane| (pane.id, pane)).collect();
        let preview = self.cells(&view.layout, &panes, cx);
        let summary = div()
            .flex_1()
            .min_w_0()
            .child(
                Label::new(format!("{} · {}", view.index, view.name))
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .when(active, |text| text.text_color(theme.primary))
                    .truncate(),
            )
            .child(
                Label::new(status)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .truncate(),
            );
        let content = div()
            .flex_1()
            .min_w_0()
            .h(px(64.))
            .child(self.button(None, target, false, cx).child(summary));
        let subject = Subject::new(&self.row.info, Selection::Window(view.id, target));
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .h(px(MAP_HEIGHT))
            .border_t_1()
            .border_color(theme.border.opacity(0.5))
            .when(active, |row| row.bg(theme.primary.opacity(0.04)))
            .child(
                div()
                    .flex_none()
                    .w(relative(0.34))
                    .h(px(64.))
                    .overflow_hidden()
                    .child(preview),
            )
            .child(self.body(
                content,
                subject,
                format!("管理窗口 {} {}", self.row.info.name, view.index),
                cx,
            ))
    }

    fn cells(
        &self,
        layout: &Layout,
        panes: &HashMap<u32, &PaneInfo>,
        cx: &Context<Manager>,
    ) -> Div {
        let theme = cx.theme();
        let cell = div().size_full().min_w_0().min_h_0();
        match layout.cell() {
            Cell::Pane(id) => {
                let pane = panes[id];
                let active = self.active(*id);
                let visible = self.visible(*id);
                let content = div()
                    .size_full()
                    .overflow_hidden()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .when(!visible, |cell| cell.border_dashed())
                    .when(visible, |cell| cell.bg(theme.muted))
                    .when(active, |cell| {
                        cell.bg(theme.primary.opacity(0.12))
                            .border_color(theme.primary)
                    })
                    .child(
                        self.button(Some(pane), *id, true, cx)
                            .xsmall()
                            .p_0()
                            .when(active, |button| button.text_color(theme.primary))
                            .when(!visible, |button| button.text_color(theme.muted_foreground))
                            .label(format!("{} {}", pane.index, pane.command)),
                    );
                if self.row.writable() && self.manager.ready() {
                    cell.child(
                        Subject::new(&self.row.info, Selection::Pane(*id)).context(content, cx),
                    )
                } else {
                    cell.child(content)
                }
            }
            Cell::Split(axis, children) => cell
                .flex()
                .gap(px(2.))
                .when(*axis == Axis::Rows, |cell| cell.flex_col())
                .children(children.iter().map(|part| {
                    self.cells(part, panes, cx)
                        .flex_basis(px(0.))
                        .flex_grow(f32::from(part.span(*axis)))
                })),
        }
    }
}
