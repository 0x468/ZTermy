use std::time::{Duration, Instant};

use alacritty_terminal::{grid::Dimensions, index::Line, term::TermMode};
use gpui_kit::{
    base::{Presence, Transition},
    component::ActiveTheme,
    *,
};

use super::Terminal;
use crate::app::grip::Hint;

const TRIM_DELAY: Duration = Duration::from_secs(1);
const TRIM_BATCH: usize = 256;

#[derive(Default)]
pub(super) enum HistoryTrim {
    #[default]
    Idle,
    AfterAlt,
    Scheduled {
        ready: Instant,
        done: usize,
        _task: Task<()>,
    },
}

impl Terminal {
    pub(super) fn resume_history_trim(&mut self, cx: &mut Context<Self>) {
        match &mut self.history_trim {
            HistoryTrim::AfterAlt if !self.screen.term.mode().contains(TermMode::ALT_SCREEN) => {
                self.schedule_history_trim(cx);
            }
            // A flood of output rotates the same row buffers through the grid.
            HistoryTrim::Scheduled { ready, .. } => {
                *ready = (*ready).max(cx.background_executor().now() + Duration::from_millis(100));
            }
            _ => {}
        }
    }

    pub(super) fn schedule_history_trim(&mut self, cx: &mut Context<Self>) {
        // Resizing in a full-screen app also resizes the inaccessible primary grid.
        self.history_trim = if self.screen.term.mode().contains(TermMode::ALT_SCREEN) {
            HistoryTrim::AfterAlt
        } else if self.screen.term.grid().history_size() == 0 {
            HistoryTrim::Idle
        } else if let HistoryTrim::Scheduled { ready, done, .. } = &mut self.history_trim {
            *ready = cx.background_executor().now() + TRIM_DELAY;
            *done = 0;
            return;
        } else {
            let task = cx.spawn(async move |view, cx| {
                let mut delay = TRIM_DELAY;
                loop {
                    cx.background_executor().timer(delay).await;
                    let Ok(Some(next)) = view.update(cx, Self::trim_history) else {
                        break;
                    };
                    delay = next;
                }
            });
            HistoryTrim::Scheduled {
                ready: cx.background_executor().now() + TRIM_DELAY,
                done: 0,
                _task: task,
            }
        };
    }

    fn trim_history(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
        let HistoryTrim::Scheduled { ready, done, .. } = &mut self.history_trim else {
            return None;
        };
        let now = cx.background_executor().now();
        if *ready > now {
            return Some(*ready - now);
        }
        // Never take a parse job back from the background reader for maintenance.
        let Some(screen) = self.screen.idle_screen() else {
            return Some(Duration::from_millis(100));
        };
        if screen.term.mode().contains(TermMode::ALT_SCREEN) {
            self.history_trim = HistoryTrim::AfterAlt;
            return None;
        }
        let grid = screen.term.grid_mut();
        let remaining = grid.history_size().saturating_sub(*done);
        let count = remaining.min(TRIM_BATCH);
        for depth in (remaining - count)..remaining {
            // Row has no shrink_to_fit. Splitting at zero moves every cell to
            // a right-sized buffer and returns the empty, oversized allocation.
            drop(grid[Line(-1 - depth as i32)].front_split_off(0));
        }
        if count == remaining {
            self.history_trim = HistoryTrim::Idle;
            None
        } else {
            *done += count;
            Some(Duration::from_millis(16))
        }
    }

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
