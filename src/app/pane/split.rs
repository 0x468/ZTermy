use gpui_kit::{
    base::InteractiveElementExt,
    component::{ActiveTheme, resizable::resize_handle},
    *,
};

use super::{Files, Pane};
use crate::app::{splits::GAP, theme};

pub(in crate::app) const DEFAULT: Pixels = px(310.);
pub(in crate::app) const MIN: Pixels = px(260.);
pub(in crate::app) const MAX: Pixels = px(640.);
const STEP: Pixels = px(20.);

fn maximum(window: &Window) -> Pixels {
    (window.viewport_size().width * 0.45).floor().min(MAX)
}

pub(super) struct FileSplit {
    pub open: bool,
    pub preferred: Pixels,
    anchor: Pixels,
    pub focus: FocusHandle,
}

impl FileSplit {
    pub fn new(cx: &App) -> Self {
        Self {
            open: false,
            preferred: DEFAULT,
            anchor: px(0.),
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    fn width(&self, window: &Window) -> Pixels {
        self.preferred.min(maximum(window))
    }
}

#[derive(Clone)]
struct ResizeFiles(WeakEntity<Pane>);

impl ResizeFiles {
    fn move_to(&self, x: Pixels, window: &Window, cx: &mut App) {
        let _ = self.0.update(cx, |pane, cx| {
            if pane.active {
                pane.resize_files(pane.file_split.anchor - x, window, cx);
            }
        });
    }
}

impl Pane {
    fn resize_files(&mut self, requested: Pixels, window: &Window, cx: &mut Context<Self>) {
        let width = requested.round().max(MIN).min(maximum(window));
        if width != self.file_split.width(window) {
            self.file_split.preferred = width;
            cx.notify();
        }
    }

    fn reset_width(&mut self, width: Pixels, cx: &mut Context<Self>) {
        self.file_split.preferred = width;
        cx.notify();
    }

    fn divider_key(
        &mut self,
        event: &KeyDownEvent,
        default_width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.modifiers != Modifiers::default() {
            return;
        }
        let width = self.file_split.width(window);
        match key.key.as_str() {
            "left" => self.resize_files(width + STEP, window, cx),
            "right" => self.resize_files(width - STEP, window, cx),
            "home" => self.resize_files(MIN, window, cx),
            "end" => self.resize_files(maximum(window), window, cx),
            "enter" => self.reset_width(default_width, cx),
            "escape" => self.focus_content(window, cx),
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn file_panel(
        &self,
        files: Entity<Files>,
        default_width: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if Self::narrow(window) {
            return div().min_w_0().flex_1().child(files);
        }
        let width = self.file_split.width(window);
        let pane = cx.weak_entity();
        let ring = cx.theme().ring;
        let divider = resize_handle("resize-remote-files", Axis::Horizontal)
            .track_focus(&self.file_split.focus)
            .focus(move |style| style.bg(ring.opacity(0.35)))
            .role(Role::Slider)
            .aria_label("远端文件面板宽度")
            .aria_orientation(Orientation::Horizontal)
            .aria_min_numeric_value(f32::from(MIN) as f64)
            .aria_max_numeric_value(f32::from(maximum(window)) as f64)
            .aria_numeric_value(f32::from(width) as f64)
            .aria_numeric_value_step(f32::from(STEP) as f64)
            .on_a11y_action(AccessibleAction::SetValue, move |data, window, cx| {
                if let Some(accesskit::ActionData::NumericValue(value)) = data {
                    let _ = pane.update(cx, |pane, cx| {
                        pane.resize_files(px(*value as f32), window, cx)
                    });
                }
            })
            .on_key_down(cx.listener(move |pane, event, window, cx| {
                pane.divider_key(event, default_width, window, cx)
            }))
            .on_double_click(cx.listener(move |pane, _, _, cx| pane.reset_width(default_width, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |pane, event: &MouseDownEvent, _, _| {
                    pane.file_split.anchor = event.position.x + width;
                }),
            )
            .on_drag(ResizeFiles(cx.weak_entity()), |drag, _, window, cx| {
                drag.move_to(window.mouse_position().x, window, cx);
                cx.new(|_| Empty)
            })
            .on_drag_move(|event: &DragMoveEvent<ResizeFiles>, window, cx| {
                event
                    .drag(cx)
                    .clone()
                    .move_to(event.event.position.x, window, cx)
            });
        div()
            .relative()
            .flex_shrink_0()
            .w(width)
            .pl(GAP)
            .child(theme::panel(cx).size_full().child(files))
            .child(
                div()
                    .absolute()
                    .left(GAP * 0.5)
                    .top_0()
                    .h_full()
                    .child(divider),
            )
    }
}
