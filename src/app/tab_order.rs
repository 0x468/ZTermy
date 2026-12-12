use std::time::Instant;

use gpui_kit::{
    component::{ActiveTheme, tab::Tab},
    prelude::FluentBuilder,
    *,
};

use super::{Workspace, tab_strip::MAX_TAB_WIDTH};

pub(super) struct DraggedTab(EntityId);

struct Preview {
    title: SharedString,
    offset: Point<Pixels>,
    scroll: ScrollHandle,
    start: Point<Pixels>,
    last_frame: Instant,
    _cancel: Subscription,
}

impl DraggedTab {
    pub(super) fn attach(tab: Tab, id: EntityId, title: SharedString, scroll: ScrollHandle) -> Tab {
        tab.on_drag(Self(id), move |_, offset, _, cx| {
            cx.new(|cx| Preview {
                title: title.clone(),
                offset,
                start: scroll.offset(),
                scroll: scroll.clone(),
                last_frame: Instant::now(),
                _cancel: cx.intercept_keystrokes(|event, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_active_drag(window);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }),
            })
        })
    }
}

impl Preview {
    fn scroll_at_edge(&mut self, mouse: Point<Pixels>, window: &Window) {
        let now = Instant::now();
        let seconds = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        let area = self.scroll.bounds();
        if !area.contains(&mouse) {
            return;
        }
        let left = (area.left() + px(36.) - mouse.x).max(px(0.));
        let right = (mouse.x + px(36.) - area.right()).max(px(0.));
        let offset = self.scroll.offset();
        let x = (offset.x + (left - right) * (seconds * 18.))
            .clamp(-self.scroll.max_offset().x, px(0.));
        if x != offset.x {
            self.scroll.set_offset(point(x, offset.y));
            window.request_animation_frame();
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        // Edge scrolling is temporary. A successful move requests its own reveal.
        self.scroll.set_offset(self.start);
    }
}

// Kit lays out the tabs before applying the scroll offset. Use the same
// insertion boundary for the preview and the final mouse-up.
fn drop_slot(scroll: &ScrollHandle, mouse: Point<Pixels>) -> Option<(usize, Pixels)> {
    let viewport = scroll.bounds();
    if !viewport.contains(&mouse) {
        return None;
    }
    let x = mouse.x - scroll.offset().x;
    let mut slot = 0;
    let mut edge = viewport.left();
    while let Some(tab) = scroll.bounds_for_item(slot) {
        if x < tab.center().x {
            edge = tab.left();
            break;
        }
        edge = tab.right();
        slot += 1;
    }
    let marker = (edge + scroll.offset().x).clamp(viewport.left(), viewport.right());
    Some((slot, marker))
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mouse = window.mouse_position();
        self.scroll_at_edge(mouse, window);
        let origin = mouse - self.offset;
        let area = self.scroll.bounds();
        let theme = cx.theme();
        div()
            .relative()
            .when_some(drop_slot(&self.scroll, mouse), |layer, (_, edge)| {
                layer.child(
                    div()
                        .absolute()
                        .left(edge - origin.x - px(1.))
                        .top(area.top() - origin.y + px(5.))
                        .w(px(2.))
                        .h(area.size.height - px(10.))
                        .rounded_full()
                        .bg(theme.drag_border),
                )
            })
            .child(
                div()
                    .relative()
                    .left(
                        self.offset
                            .x
                            .min(window.viewport_size().width - origin.x - MAX_TAB_WIDTH),
                    )
                    .top(self.offset.y + px(12.))
                    .max_w(MAX_TAB_WIDTH)
                    .px_3()
                    .py_1()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.tokens.tab_active)
                    .text_color(theme.tab_foreground)
                    .shadow_md()
                    .child(div().truncate().child(self.title.clone())),
            )
    }
}

impl Workspace {
    pub(super) fn drop_tab(
        &mut self,
        drag: &DraggedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((slot, _)) = drop_slot(&self.tab_scroll, window.mouse_position())
            && let Some(from) = self.tabs.iter().position(|tab| tab.id() == drag.0)
        {
            let to = slot - usize::from(slot > from);
            self.move_tab(from, to, cx);
        }
    }

    pub(super) fn shift_tab(&mut self, from: usize, delta: isize, cx: &mut Context<Self>) {
        let to = from.saturating_add_signed(delta).min(self.tabs.len() - 1);
        self.move_tab(from, to, cx);
    }

    fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        let moved = self.tabs.remove(from);
        self.tabs.insert(to, moved);
        let new_index = |index| {
            if index == from {
                to
            } else if (from..=to).contains(&index) {
                index - 1
            } else if (to..from).contains(&index) {
                index + 1
            } else {
                index
            }
        };
        self.active = new_index(self.active);
        if let Some(edit) = &mut self.editing_name {
            edit.index = new_index(edit.index);
        }
        self.hovered_tab = None;
        self.tab_scroll.scroll_to_item(to);
        cx.notify();
    }
}
