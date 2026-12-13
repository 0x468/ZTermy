mod floating;
mod toolbar;

use std::time::{Duration, Instant};

use alacritty_terminal::{
    grid::{Dimensions, Grid, Scroll},
    index::{Point as CellPoint, Side},
    selection::{Selection, SelectionType},
    term::cell::Cell,
};
use gpui_kit::{
    component::input::{InputEvent, InputState},
    *,
};
use ztermy::terminal::search::{Hit, Search, selected_query};

use super::{FindChanged, Terminal};

const REFRESH_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy)]
pub(super) struct Options {
    case_sensitive: bool,
    whole_word: bool,
    fade: bool,
    delay: Duration,
    position: Option<Point<Pixels>>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            whole_word: false,
            fade: false,
            delay: Duration::from_secs(3),
            position: None,
        }
    }
}

enum Pending {
    Output,
    Reflow(Instant),
}

pub(super) struct FindBar {
    pub(super) field: Entity<InputState>,
    pub(super) resume: bool,
    floating: floating::Floating,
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

    pub(super) fn move_to_window(&mut self, window: &mut Window, cx: &mut Context<Terminal>) {
        crate::app::input::rebind_input(&self.field, window, cx);
        self.floating = Default::default();
        self._input = Self::bind_input(&self.field, window, cx);
    }

    fn bind_input(
        field: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Terminal>,
    ) -> Subscription {
        cx.subscribe_in(
            field,
            window,
            |view, field, event, window, cx| match event {
                InputEvent::Change => view.set_find_query(field.read(cx).value().as_ref(), cx),
                InputEvent::PressEnter { shift, .. } => view.step_find(*shift, window, cx),
                InputEvent::Focus => {
                    if let Some(find) = &mut view.find
                        && !find.resume
                    {
                        find.resume = true;
                        view.select_find_result(false);
                        cx.notify();
                    }
                }
                InputEvent::Blur => {}
            },
        )
    }
}

impl Terminal {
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
        let subscription = FindBar::bind_input(&field, window, cx);
        field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        self.find = Some(FindBar {
            field,
            resume: true,
            floating: Default::default(),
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
        // Escape may already have cancelled an in-progress drag.
        if window.default_prevented() || find.field.read(cx).is_composing() {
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
            let compiled = Search::with_options(
                text,
                self.find_options.case_sensitive,
                self.find_options.whole_word,
            );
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
        if find.resume {
            self.select_find_result(reveal);
        }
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
            find.resume = true;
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
