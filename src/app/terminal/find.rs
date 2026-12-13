use std::time::{Duration, Instant};

use alacritty_terminal::{
    grid::{Dimensions, Grid, Scroll},
    index::{Point as CellPoint, Side},
    selection::{Selection, SelectionType},
    term::cell::Cell,
};
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::terminal::search::{Hit, Search, selected_query};

use super::{FindChanged, Terminal};

const REFRESH_INTERVAL: Duration = Duration::from_millis(100);

enum Pending {
    Output,
    Reflow(Instant),
}

pub(super) struct FindBar {
    pub(super) field: Entity<InputState>,
    focus: FocusHandle,
    search: Option<Search>,
    too_long: bool,
    active: Option<usize>,
    pub(super) follow_match: bool,
    visible: Vec<Hit>,
    offset: Option<usize>,
    pending: Option<Pending>,
    refresh: Option<Task<()>>,
    _input: Subscription,
}

impl FindBar {
    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        // The field can receive focus before its toolbar's first frame.
        self.field.focus_handle(cx).is_focused(window) || self.focus.contains_focused(window, cx)
    }

    pub(super) fn highlights(&mut self, grid: &Grid<Cell>) -> &[Hit] {
        if self.pending.is_some() {
            return &[];
        }
        if self.offset != Some(grid.display_offset()) {
            self.visible = self
                .search
                .as_ref()
                .map_or_else(Vec::new, |search| search.visible(grid));
            self.offset = Some(grid.display_offset());
        }
        &self.visible
    }

    fn toolbar(&self, cx: &mut Context<Terminal>) -> impl IntoElement {
        let total = self.search.as_ref().map_or(0, Search::count);
        let status = if self.too_long {
            "查找内容过长".to_string()
        } else if let Some(current) = self.active {
            format!("{} / {total}", current + 1)
        } else if self.search.is_some() {
            "无匹配".to_string()
        } else {
            String::new()
        };
        div()
            .id("terminal-find")
            .track_focus(&self.focus)
            .when(!self.field.read(cx).is_composing(), |bar| {
                bar.key_context("TerminalFind")
            })
            .flex()
            .items_center()
            .justify_end()
            .gap_0p5()
            .w_full()
            .pr_1()
            .border_r_1()
            .border_color(cx.theme().border)
            .capture_key_down(cx.listener(Terminal::find_key))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(350.))
                    .child(Input::new(&self.field).small().aria_label("查找终端内容")),
            )
            .when(!status.is_empty(), |bar| {
                bar.child(
                    LiveRegion::new("find-count", status)
                        .text_xs()
                        .px_0p5()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .child(
                Button::new("find-prev")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronUp)
                    .accessibility_label("上一个匹配")
                    .tooltip("上一个匹配 · Shift+Enter")
                    .disabled(total == 0)
                    .on_click(cx.listener(|view, _, window, cx| view.step_find(true, window, cx))),
            )
            .child(
                Button::new("find-next")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronDown)
                    .accessibility_label("下一个匹配")
                    .tooltip("下一个匹配 · Enter")
                    .disabled(total == 0)
                    .on_click(cx.listener(|view, _, window, cx| view.step_find(false, window, cx))),
            )
            .child(
                Button::new("find-close")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .accessibility_label("关闭查找")
                    .tooltip("关闭查找 · Esc")
                    .on_click(cx.listener(|view, _, window, cx| view.close_find(window, cx))),
            )
    }
}

impl Terminal {
    pub(in crate::app) fn find_toolbar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.find
            .as_ref()
            .map(|find| find.toolbar(cx).into_any_element())
    }

    pub(in crate::app) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_image_paste(cx);
        if let Some(find) = &self.find {
            find.field.update(cx, |field, cx| {
                field.focus(window, cx);
                field.select_all(window, cx);
            });
            return;
        }
        let term = &self.screen.term;
        let query = term
            .selection
            .as_ref()
            .and_then(|s| s.to_range(term))
            .and_then(|s| selected_query(term.grid(), s))
            .unwrap_or_default();
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("查找终端内容")
                .default_value(query.clone())
        });
        let subscription =
            cx.subscribe_in(
                &field,
                window,
                |view, field, event, window, cx| match event {
                    InputEvent::Change => view.set_find_query(field.read(cx).value().as_ref(), cx),
                    InputEvent::PressEnter { shift, .. } => view.step_find(*shift, window, cx),
                    _ => {}
                },
            );
        field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        self.find = Some(FindBar {
            field,
            focus: cx.focus_handle(),
            search: None,
            too_long: false,
            active: None,
            follow_match: true,
            visible: Vec::new(),
            offset: None,
            pending: None,
            refresh: None,
            _input: subscription,
        });
        self.set_find_query(&query, cx);
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        window.focus(&self.focus, cx);
        cx.emit(FindChanged);
        cx.notify();
    }

    fn find_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(find) = &self.find else { return };
        if find.field.read(cx).is_composing() {
            return;
        }
        let key = &event.keystroke;
        let control_shift = key.modifiers == Modifiers::control_shift();
        match key.key.as_str() {
            "escape" => self.close_find(window, cx),
            "f" | "f3" if control_shift => self.open_find(window, cx),
            "c" if control_shift => {
                // A column change clears the selection before the next refresh.
                if matches!(find.pending, Some(Pending::Reflow(_))) {
                    self.refresh_find(false);
                    cx.emit(FindChanged);
                    cx.notify();
                }
                self.copy_selection(cx);
            }
            "f3" => self.step_find(key.modifiers.shift, window, cx),
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn set_find_query(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(find) = &mut self.find {
            let compiled = Search::literal(text);
            find.too_long = compiled.is_err();
            let current = find.search.take().filter(|_| find.pending.is_none());
            find.search = compiled.ok().flatten();
            if let Some(search) = &mut find.search {
                match current {
                    Some(previous) => search.reuse_grid(previous),
                    None => search.rebuild(self.screen.term.grid()),
                }
            }
            find.pending = None;
            find.follow_match = true;
            self.refresh_find(true);
            cx.emit(FindChanged);
            cx.notify();
        }
    }

    pub(super) fn find_output_changed(&mut self) {
        if let Some(find) = &mut self.find
            && find.search.is_some()
        {
            find.pending.get_or_insert(Pending::Output);
        }
    }

    pub(super) fn find_grid_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(find) = &mut self.find
            && find.search.is_some()
        {
            let deadline = cx.background_executor().now() + REFRESH_INTERVAL;
            find.pending = Some(Pending::Reflow(deadline));
            cx.notify();
        }
    }

    pub(super) fn schedule_find_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        if find.pending.is_none() || find.refresh.is_some() {
            return;
        }
        // Output refreshes periodically. A continuous resize waits for the
        // final grid, with one timer per query even during rapid movement.
        let mut timer = cx.background_executor().timer(REFRESH_INTERVAL);
        find.refresh = Some(cx.spawn(async move |view, cx| {
            loop {
                timer.await;
                let Ok(Some(next)) = view.update(cx, Self::poll_find_refresh) else {
                    break;
                };
                timer = next;
            }
        }));
    }

    fn poll_find_refresh(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        if let Some(Pending::Reflow(deadline)) = self.find.as_ref()?.pending {
            let executor = cx.background_executor();
            let now = executor.now();
            if deadline > now {
                return Some(executor.timer(deadline - now));
            }
        }
        self.refresh_find(false);
        cx.emit(FindChanged);
        cx.notify();
        None
    }

    fn refresh_find(&mut self, reveal: bool) {
        let Some(find) = &mut self.find else { return };
        find.refresh = None;
        let pending = find.pending.take();
        let reflow = matches!(pending, Some(Pending::Reflow(_)));
        find.offset = None;
        let term = &mut self.screen.term;
        let origin = term
            .selection
            .as_ref()
            .and_then(|s| s.to_range(term))
            .map(|s| s.start)
            .unwrap_or_else(|| {
                CellPoint::new(
                    term.bottommost_line() - term.grid().display_offset() as i32,
                    term.last_column(),
                )
            });
        find.active = find.search.as_mut().and_then(|search| {
            if reflow {
                if let Some(index) = search.reflow(term.grid(), find.active) {
                    return Some(index);
                }
            } else if pending.is_some() {
                search.rebuild(term.grid());
            }
            search.near(term.grid(), origin)
        });
        let reveal = reveal || (reflow && find.follow_match);
        self.select_find_result(reveal);
    }

    fn select_find_result(&mut self, reveal: bool) {
        let Some(find) = &self.find else { return };
        let term = &mut self.screen.term;
        let hit = find
            .search
            .as_ref()
            .zip(find.active)
            .and_then(|(search, index)| search.hit(term.grid(), index));
        term.selection = hit.map(|hit| {
            let start = *hit.start();
            let row = start.line.0 + term.grid().display_offset() as i32;
            let height = term.screen_lines() as i32;
            if reveal && !(0..height).contains(&row) {
                term.scroll_display(Scroll::Delta(height / 2 - row));
                self.pointer.reset_scroll();
            }
            let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
            selection.update(*hit.end(), Side::Right);
            selection
        });
    }

    fn step_find(&mut self, previous: bool, window: &mut Window, cx: &mut Context<Self>) {
        let pending = self
            .find
            .as_ref()
            .is_some_and(|find| find.pending.is_some());
        if pending {
            self.refresh_find(false);
        }
        let Some(find) = &mut self.find else { return };
        if let (Some(search), Some(index)) = (&find.search, find.active) {
            let count = search.count();
            find.follow_match = true;
            find.active = Some(if previous {
                (index + count - 1) % count
            } else {
                (index + 1) % count
            });
            window.focus(&find.field.focus_handle(cx), cx);
            self.select_find_result(true);
        } else if !pending {
            return;
        }
        cx.emit(FindChanged);
        cx.notify();
    }
}
