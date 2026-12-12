use std::time::Duration;

use gpui_kit::{
    base::{Presence, Transition},
    component::ActiveTheme,
    *,
};

use super::Terminal;
use crate::app::grip::Hint;

impl Terminal {
    pub(super) fn show_grid_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(
            cx.active_drag_cursor_style(),
            Some(CursorStyle::ResizeColumn | CursorStyle::ResizeRow)
        ) {
            return;
        }
        Hint::show(self, cx, Duration::from_millis(500), |term| {
            term.size_hint.get_or_insert_default()
        });
        // The canvas measures the new grid after the overlay has been laid out.
        window.request_animation_frame();
    }

    pub(super) fn grid_label(&mut self, window: &mut Window, cx: &mut App) -> Option<Div> {
        let hint = self.size_hint.as_ref()?;
        let fade = Transition::new(Duration::from_millis(80))
            .easing(cx.theme().motion_tokens().easing_move.clone());
        let label = Presence::new("grid-label", hint.visible())
            .transition(fade)
            .sample(window, cx);
        if !label.should_render() {
            self.size_hint = None;
            return None;
        }
        let grid = self.screen.size();
        let theme = cx.theme();
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("terminal-grid-size")
                        .opacity(label.progress)
                        .role(Role::Status)
                        .aria_label(format!("{} 列，{} 行", grid.cols, grid.rows))
                        .px_2()
                        .py_1()
                        .text_xs()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.popover)
                        .text_color(theme.popover_foreground)
                        .shadow_sm()
                        .child(format!("{} × {}", grid.cols, grid.rows)),
                ),
        )
    }
}
