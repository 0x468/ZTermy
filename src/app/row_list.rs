use gpui_kit::{
    component::{
        ElementExt,
        scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode},
    },
    *,
};

pub(super) struct RowList {
    scroll: UniformListScrollHandle,
    pub focus: FocusHandle,
    pub height: Pixels,
    restore: Subscription,
}

impl RowList {
    pub fn new<V: 'static>(height: Pixels, window: &mut Window, cx: &mut Context<V>) -> Self {
        let focus = cx.focus_handle();
        Self {
            scroll: UniformListScrollHandle::new(),
            restore: Self::watch_focus(focus.clone(), window, cx),
            focus,
            height,
        }
    }

    pub fn move_to_window<V: 'static>(&mut self, window: &mut Window, cx: &mut Context<V>) {
        self.restore = Self::watch_focus(self.focus.clone(), window, cx);
    }

    pub(super) fn watch_focus<V: 'static>(
        list: FocusHandle,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Subscription {
        // A row can disappear while its button owns keyboard focus.
        cx.on_focus_lost(window, move |_, window, cx| {
            if window.focus_lost_restore_target(cx).as_ref() == Some(&list) {
                window.focus(&list, cx);
                window.defer(cx, |window, _| window.refresh());
            }
        })
    }

    pub fn view(
        &self,
        list: UniformList,
        row: &FocusHandle,
        selected: impl FnOnce(&App) -> Option<usize> + 'static,
    ) -> Div {
        let scroll = self.scroll.clone();
        let row = row.clone();
        let focus = self.focus.clone();
        div()
            .relative()
            .track_focus(&self.focus)
            // Kit inserts this callback as a child. Resize before the list picks its rows.
            .on_prepaint(move |bounds, window, cx| {
                if focus.is_focused(window) {
                    // After scrolling back, return Enter and the focus ring to the mounted button.
                    window.defer(cx, move |window, cx| {
                        if focus.is_focused(window) && focus.contains(&row, window) {
                            window.focus(&row, cx);
                        }
                    });
                } else if row.is_focused(window)
                    && bounds.size.height < scroll.viewport_bounds().size.height
                    && let Some(index) = selected(cx)
                {
                    scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                }
            })
            .child(list.track_scroll(&self.scroll).size_full())
            .child(Scrollbar::vertical(&self.scroll).mode(ScrollbarMode::Always))
    }

    pub fn reveal(&self, row: usize) {
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
    }

    pub fn row_top(&self, row: usize) -> Pixels {
        self.scroll.offset().y + self.height * row
    }

    // Exclude the scrollbar. Clip partially visible targets to the list viewport.
    pub fn drop_area<T>(
        &self,
        mouse: Point<Pixels>,
        target: impl FnOnce(usize) -> Option<T>,
    ) -> Option<(Bounds<Pixels>, Option<T>)> {
        let mut area = self.scroll_handle().bounds();
        area.size.width -= px(12.);
        if !area.contains(&mouse) {
            return None;
        }
        let row = ((mouse.y - area.top() - self.row_top(0)) / self.height).floor() as usize;
        let child = target(row);
        if child.is_some() {
            let origin = point(area.left(), area.top() + self.row_top(row));
            area = area.intersect(&Bounds::new(origin, size(area.size.width, self.height)));
        }
        area.origin.x += px(6.);
        area.size.width -= px(10.);
        Some((area, child))
    }

    pub fn scroll_handle(&self) -> ScrollHandle {
        self.scroll.0.borrow().base_handle.clone()
    }

    pub fn restore_row_top(&self, row: usize, top: Pixels) {
        self.scroll
            .set_offset(point(px(0.), (top - self.height * row).min(px(0.))));
    }

    pub fn reset(&self) {
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub fn target(
        &self,
        key: &Keystroke,
        index: usize,
        count: usize,
        enabled: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        if key.modifiers != Modifiers::default() {
            return None;
        }
        self.movement(&key.key, index, count, enabled)
    }

    pub fn movement(
        &self,
        key: &str,
        index: usize,
        count: usize,
        enabled: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let last = count - 1;
        let page = || {
            (self.scroll.viewport_bounds().size.height / self.height)
                .floor()
                .max(1.) as usize
        };
        let (target, forward) = match key {
            "home" => (0, true),
            "end" => (last, false),
            "up" => (index.saturating_sub(1), false),
            "down" => ((index + 1).min(last), true),
            "pageup" => (index.saturating_sub(page()), false),
            "pagedown" => ((index + page()).min(last), true),
            _ => return None,
        };
        // Skip unavailable entries, including a disabled run at either end of a page.
        if forward {
            (target..count)
                .find(|&i| enabled(i))
                .or_else(|| (index..target).rfind(|&i| enabled(i)))
        } else {
            (0..=target)
                .rfind(|&i| enabled(i))
                .or_else(|| (target + 1..=index).find(|&i| enabled(i)))
        }
    }
}
