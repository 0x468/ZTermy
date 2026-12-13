use std::{cell::Cell, rc::Rc};

use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    term::TermMode,
    vte::ansi::{Color, NamedColor},
};
use gpui_kit::{
    component::scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode},
    *,
};
use ztermy::terminal::palette;

use super::{
    Terminal,
    paint::{Geometry, PADDING, ink},
};

#[derive(Clone, Copy, Default, PartialEq)]
struct Metrics {
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    history: usize,
    top: usize,
    foreground: Hsla,
}

#[derive(Clone, Default)]
struct Handle {
    metrics: Metrics,
    // Kit delivers a drag without a view context and schedules the next render.
    requested: Rc<Cell<Option<(usize, usize)>>>,
}

pub(super) struct HistoryBar {
    handle: Handle,
    terminal: WeakEntity<Terminal>,
}

impl HistoryBar {
    pub(super) fn new(terminal: WeakEntity<Terminal>) -> Self {
        Self {
            handle: Handle::default(),
            terminal,
        }
    }

    pub(super) fn discard_request(&self) {
        self.handle.requested.set(None);
    }
}

impl ScrollbarHandle for Handle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.metrics.bounds
    }

    fn content_size(&self) -> Size<Pixels> {
        let m = self.metrics;
        size(
            PADDING,
            m.bounds.size.height + m.line_height * m.history as f32,
        )
    }

    fn offset(&self) -> Point<Pixels> {
        let m = self.metrics;
        point(px(0.), -m.line_height * m.top as f32)
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let metrics = self.metrics;
        let row = (-offset.y / metrics.line_height).round() as usize;
        self.requested.set(Some((row, metrics.history)));
    }
}

impl Terminal {
    fn scroll_to_history_row(&mut self, row: usize, previous_max: usize) {
        if self.ime.active() {
            return;
        }
        let grid = self.screen.term.grid();
        let scroll = if row >= previous_max {
            Scroll::Bottom
        } else {
            let top = grid.history_size() - grid.display_offset();
            Scroll::Delta(top as i32 - row as i32)
        };
        self.jump_history(scroll);
    }

    pub(super) fn history_key(&self, key: &Keystroke) -> Option<Scroll> {
        if key.modifiers != Modifiers::control_shift()
            || self
                .screen
                .term
                .mode()
                .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
        {
            return None;
        }
        match key.key.as_str() {
            "pageup" => Some(Scroll::PageUp),
            "pagedown" => Some(Scroll::PageDown),
            "home" => Some(Scroll::Top),
            "end" => Some(Scroll::Bottom),
            _ => None,
        }
    }

    pub(super) fn jump_history(&mut self, scroll: Scroll) {
        self.pointer.reset_scroll();
        self.scroll_history(scroll);
    }

    pub(super) fn scroll_history(&mut self, scroll: Scroll) {
        let term = &mut self.screen.term;
        let before = term.grid().display_offset();
        term.scroll_display(scroll);
        if let Some(find) = &mut self.find
            && term.grid().display_offset() != before
        {
            find.follow_match = false;
        }
    }

    pub(super) fn update_history_layout(&self, cx: &mut App) {
        let grid = self.screen.term.grid();
        let history = grid.history_size();
        let Geometry { area, height, .. } = self.geometry;
        let metrics = Metrics {
            bounds: Bounds::new(area.top_right(), size(PADDING, area.size.height)),
            line_height: height,
            history,
            top: history - grid.display_offset(),
            foreground: ink(palette::resolve(
                Color::Named(NamedColor::Foreground),
                self.screen.term.colors(),
            )),
        };
        if self.history.read(cx).handle.metrics != metrics {
            self.history.update(cx, |bar, cx| {
                bar.handle.metrics = metrics;
                cx.notify();
            });
        }
    }

    pub(super) fn history_bar(&self) -> impl IntoElement + use<> {
        self.history.clone().cached(
            StyleRefinement::default()
                .absolute()
                .right_0()
                .top(PADDING)
                .bottom(PADDING)
                .w(PADDING),
        )
    }
}

impl Render for HistoryBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let requested = self.handle.requested.take();
        let Metrics {
            history,
            top,
            foreground: fg,
            ..
        } = self.handle.metrics;
        if history == 0 {
            return Empty.into_any_element();
        }
        if let Some((row, max)) = requested {
            let _ = self.terminal.update(cx, |term, cx| {
                term.scroll_to_history_row(row, max);
                cx.notify();
            });
        }
        let scrollbar = Scrollbar::vertical(&self.handle)
            .mode(ScrollbarMode::Always)
            .styles(|s| {
                s.track(|t| {
                    t.width(PADDING)
                        .bg(transparent_black())
                        .border_color(transparent_black())
                })
                .thumb(|t| t.inset(px(2.)).bg(fg.opacity(0.50)))
                .thumb_hover(|t| t.bg(fg.opacity(0.75)))
                .thumb_active(|t| t.bg(fg))
            });
        let terminal = self.terminal.clone();
        div()
            .id("terminal-history")
            .size_full()
            .role(Role::Slider)
            .aria_label("终端历史位置")
            .aria_orientation(Orientation::Vertical)
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(history as f64)
            .aria_numeric_value(top as f64)
            .aria_numeric_value_step(1.)
            .on_scroll(cx.listener(|view, event, window, cx| {
                let _ = view
                    .terminal
                    .update(cx, |term, cx| term.scroll(event, window, cx));
            }))
            .on_a11y_action(AccessibleAction::SetValue, move |data, _, cx| {
                if let Some(accesskit::ActionData::NumericValue(value)) = data {
                    let _ = terminal.update(cx, |term, cx| {
                        term.scroll_to_history_row(value.round() as usize, history);
                        cx.notify();
                    });
                }
            })
            .child(scrollbar)
            .into_any_element()
    }
}
