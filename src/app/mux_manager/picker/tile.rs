use ztermy::ssh::mux::layout::{Axis, Cell, Layout};

use super::*;

impl Tile<'_> {
    fn button(&self, pane: &PaneInfo, cx: &Context<Manager>) -> Button {
        let session = self.session.id;
        let id = pane.id;
        let action = self.action(id);
        let label = format!(
            "{}窗格 {} {}.{}",
            action, self.session.name, self.view.index, pane.index
        );
        Button::new(("mux-pane", id as usize))
            .ghost()
            .small()
            .size_full()
            .min_w_0()
            .track_focus(self.focus(pane))
            .disabled(!self.manager.ready())
            .accessibility_label(label.clone())
            .tooltip(format!("{label} · {} · {}", self.view.name, pane.command))
            .on_click(cx.listener(move |manager, _, _, cx| {
                manager.send(
                    Operation::Visit {
                        session,
                        pane: Some(id),
                    },
                    cx,
                );
            }))
    }

    fn action(&self, id: u32) -> &'static str {
        if self.local.visible.contains(&id) {
            "切换"
        } else {
            "恢复"
        }
    }

    pub(super) fn line(&self, pane: &PaneInfo, cx: &Context<Manager>) -> Div {
        let theme = cx.theme();
        let active = self.local.active == Some(pane.id);
        let action = if active {
            "当前"
        } else {
            self.action(pane.id)
        };
        let columns = div()
            .flex()
            .items_center()
            .w_full()
            .gap_2()
            .text_sm()
            .child(
                div()
                    .w(px(50.))
                    .child(format!("{}.{}", self.view.index, pane.index)),
            )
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
            .child(div().flex_none().text_xs().child(action));
        div()
            .flex_none()
            .px_1()
            .py(px(1.))
            .h(px(LINE_HEIGHT))
            .child(
                self.button(pane, cx)
                    .when(active, |button| {
                        button
                            .bg(theme.primary.opacity(0.08))
                            .text_color(theme.primary)
                    })
                    .child(columns),
            )
    }

    pub(super) fn map(&self, cx: &Context<Manager>) -> Div {
        let session = self.session.id;
        let view = self.view;
        let visible = view
            .panes
            .iter()
            .filter(|pane| self.local.visible.contains(&pane.id));
        let open = visible.clone().count();
        let target = visible
            .max_by_key(|pane| pane.id == view.focused)
            .map_or(view.focused, |pane| pane.id);
        let action = self.action(target);
        let label = format!("{action}窗口 {} {}", self.session.name, view.index);
        let status = if open == 0 {
            format!("已隐藏 · {} 个窗格", view.panes.len())
        } else if open == view.panes.len() {
            format!("已打开 · {open} 个窗格")
        } else {
            format!("已打开 {open}/{} 个窗格", view.panes.len())
        };
        let theme = cx.theme();
        let active = view
            .panes
            .iter()
            .any(|pane| self.local.active == Some(pane.id));
        // A rotated tmux layout can put the last numbered pane on the left.
        let panes = view.panes.iter().map(|pane| (pane.id, pane)).collect();
        let preview = self.cells(&view.layout, &panes, cx);
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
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
            .child(
                div()
                    .min_w_0()
                    .flex_1()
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
                    ),
            )
            .child(
                Button::new(("mux-window", view.id as usize))
                    .small()
                    .label(action)
                    .accessibility_label(label)
                    .disabled(!self.manager.ready())
                    .on_click(cx.listener(move |manager, _, _, cx| {
                        manager.send(
                            Operation::Visit {
                                session,
                                pane: Some(target),
                            },
                            cx,
                        );
                    })),
            )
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
                let active = self.local.active == Some(*id);
                let visible = self.local.visible.contains(id);
                cell.rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .when(!visible, |cell| cell.border_dashed())
                    .when(visible, |cell| cell.bg(theme.muted))
                    .when(active, |cell| {
                        cell.bg(theme.primary.opacity(0.12))
                            .border_color(theme.primary)
                    })
                    .child(
                        self.button(pane, cx)
                            .xsmall()
                            .p_0()
                            .when(active, |button| button.text_color(theme.primary))
                            .when(!visible, |button| button.text_color(theme.muted_foreground))
                            .label(format!("{} {}", pane.index, pane.command)),
                    )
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
