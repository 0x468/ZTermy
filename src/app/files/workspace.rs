use crate::app::{input::rebind_input, splits::GAP, theme::panel};
use gpui_kit::{
    base::InteractiveElementExt,
    component::{ActiveTheme, ElementExt},
    prelude::FluentBuilder,
    *,
};
use russh_sftp::protocol::SftpString;

use super::{
    Files,
    local::{LocalFiles, Upload},
};

const MIN_WIDTH: Pixels = px(310.);
const MIN_HEIGHT: Pixels = px(160.);
const DEFAULT: f32 = 50.;
const STEP: f32 = 5.;

pub(super) struct FileWorkspace {
    pub local: Entity<LocalFiles>,
    bounds: Bounds<Pixels>,
    preferred: Size<f32>,
    divider: FocusHandle,
    local_active: bool,
    focus_events: [Subscription; 2],
}

impl FileWorkspace {
    fn watch_focus(
        local: &Entity<LocalFiles>,
        remote: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Files>,
    ) -> [Subscription; 2] {
        let local_panel = local.read(cx).panel.clone();
        [(&local_panel, true), (remote, false)].map(|(panel, local_active)| {
            cx.on_focus_in(panel, window, move |files, _, cx| {
                files.workspace.as_mut().unwrap().local_active = local_active;
                cx.notify();
            })
        })
    }
}

impl Files {
    pub(in crate::app) fn address_return(&self, window: &Window, cx: &App) -> Option<FocusHandle> {
        let nav = &self.navigation;
        if nav.field.focus_handle(cx).is_focused(window) {
            return Some(if self.selected_row().is_some() {
                nav.row.clone()
            } else {
                nav.panel.clone()
            });
        }
        self.workspace
            .as_ref()?
            .local
            .read(cx)
            .address_return(window, cx)
    }

    pub(in crate::app) fn move_to_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.owner.0.set(window.window_handle());
        self.navigation.clicks = super::entry::Clicks::new(&self.navigation.panel, window, cx);
        self.navigation.list.move_to_window(window, cx);
        rebind_input(&self.navigation.field, window, cx);
        if let Some(filter) = &mut self.navigation.filter {
            filter.rebind(&self.navigation.list.focus, window, cx);
        }
        if let Some(edit) = &self.name_edit {
            rebind_input(&edit.field, window, cx);
        }
        if let Some(workspace) = &mut self.workspace {
            workspace
                .local
                .update(cx, |files, cx| files.move_to_window(window, cx));
            workspace.focus_events =
                FileWorkspace::watch_focus(&workspace.local, &self.navigation.panel, window, cx);
        }
        cx.notify();
    }

    pub(in crate::app) fn standalone(
        &mut self,
        path: SftpString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let local = cx.new(|cx| {
            let mut files = LocalFiles::new(self.owner.clone(), window, cx);
            files.refresh(window, cx);
            files
        });
        cx.subscribe_in(&local, window, |files, _, upload: &Upload, window, cx| {
            if files.can_write() {
                files.upload_files(files.path.clone(), upload.0.clone(), window, cx);
            }
        })
        .detach();
        cx.observe(&local, |_, _, cx| cx.notify()).detach();
        self.workspace = Some(FileWorkspace {
            focus_events: FileWorkspace::watch_focus(&local, &self.navigation.panel, window, cx),
            local,
            local_active: false,
            bounds: Bounds::new(Point::default(), window.viewport_size()),
            preferred: size(DEFAULT, DEFAULT),
            divider: cx.focus_handle().tab_stop(true),
        });
        self.path = path;
    }

    pub(in crate::app) fn resume_workspace(&self, window: &mut Window, cx: &mut App) {
        let workspace = self.workspace.as_ref().unwrap();
        if workspace.local_active {
            workspace
                .local
                .update(cx, |local, cx| local.focus(window, cx));
        } else {
            self.focus_content(window, cx);
        }
    }

    fn switch_side(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "f6" && event.keystroke.modifiers == Modifiers::default() {
            if !event.is_held {
                let workspace = self.workspace.as_mut().unwrap();
                workspace.local_active = !workspace.local_active;
                self.resume_workspace(window, cx);
            }
            window.prevent_default();
            cx.stop_propagation();
        }
    }
}

// The available height changes when transfers or reconnect controls appear.
// Clamp only the visible share so resizing the window restores each preference.
#[derive(Clone, Copy)]
struct Split {
    axis: Axis,
    min: f32,
    value: f32,
}

impl Split {
    fn new(size: Size<Pixels>, preferred: Size<f32>) -> Self {
        let (axis, minimum) = if size.width < MIN_WIDTH * 2. {
            (Axis::Vertical, MIN_HEIGHT)
        } else {
            (Axis::Horizontal, MIN_WIDTH)
        };
        let min = (minimum / size.along(axis) * 100.).min(DEFAULT);
        Self {
            axis,
            min,
            value: preferred.along(axis).clamp(min, 100. - min),
        }
    }

    fn set(self, request: f32, files: &mut Files, cx: &mut Context<Files>) {
        let workspace = files.workspace.as_mut().unwrap();
        let value = request.clamp(self.min, 100. - self.min);
        workspace.preferred = workspace.preferred.apply_along(self.axis, |_| value);
        cx.notify();
    }

    fn key(self, key: &Keystroke) -> Option<f32> {
        if key.modifiers != Modifiers::default() {
            return None;
        }
        match (self.axis, key.key.as_str()) {
            (Axis::Horizontal, "left") | (Axis::Vertical, "up") => Some(self.value - STEP),
            (Axis::Horizontal, "right") | (Axis::Vertical, "down") => Some(self.value + STEP),
            (_, "home") => Some(self.min),
            (_, "end") => Some(100. - self.min),
            (_, "enter") => Some(DEFAULT),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct Resize(WeakEntity<Files>);

impl Resize {
    fn drag_to(&self, position: Point<Pixels>, cx: &mut App) {
        let _ = self.0.update(cx, |files, cx| {
            let workspace = files.workspace.as_ref().unwrap();
            let bounds = workspace.bounds;
            let split = Split::new(bounds.size, workspace.preferred);
            let offset = (position - bounds.origin).along(split.axis);
            split.set(offset / bounds.size.along(split.axis) * 100., files, cx);
        });
    }
}

impl FileWorkspace {
    pub(super) fn view(
        &self,
        remote: Div,
        can_upload: bool,
        window: &mut Window,
        cx: &mut Context<Files>,
    ) -> Div {
        let owner = cx.weak_entity();
        self.local.update(cx, |local, cx| {
            local.set_upload_target(can_upload.then(|| owner.clone()), cx);
        });
        let area = self.bounds.size.min(&window.viewport_size());
        let split = Split::new(area, self.preferred);
        let stacked = split.axis == Axis::Vertical;
        let slider = owner.clone();
        let ring = cx.theme().ring;
        let divider = crate::app::grip::handle("sftp-divider", split.axis, false, window, cx)
            .track_focus(&self.divider)
            .focus_visible(move |style| style.bg(ring.opacity(0.35)))
            .role(Role::Slider)
            .aria_label("本机文件区比例")
            .aria_orientation(if stacked {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            })
            .aria_min_numeric_value(f64::from(split.min))
            .aria_max_numeric_value(f64::from(100. - split.min))
            .aria_numeric_value(f64::from(split.value))
            .aria_numeric_value_step(f64::from(STEP))
            .on_a11y_action(AccessibleAction::SetValue, move |data, _, cx| {
                if let Some(accesskit::ActionData::NumericValue(value)) = data {
                    let _ = slider.update(cx, |files, cx| split.set(*value as f32, files, cx));
                }
            })
            .on_key_down(cx.listener(move |files, event: &KeyDownEvent, window, cx| {
                if let Some(value) = split.key(&event.keystroke) {
                    split.set(value, files, cx);
                } else if event.keystroke.key == "escape" {
                    files.focus_content(window, cx);
                } else {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
            }))
            .on_double_click(cx.listener(move |files, _, _, cx| split.set(DEFAULT, files, cx)))
            .on_drag(Resize(owner.clone()), |drag, _, window, cx| {
                drag.drag_to(window.mouse_position(), cx);
                cx.new(|_| Empty)
            });
        let share = relative(split.value / 100.);
        let local = div()
            .min_w_0()
            .min_h_0()
            .flex_shrink_0()
            .when(stacked, |panel| panel.h(share).pb(GAP * 0.5))
            .when(!stacked, |panel| panel.w(share).pr(GAP * 0.5))
            .child(panel(cx).size_full().child(self.local.clone()));
        let last = self.bounds;
        div()
            .size_full()
            .bg(cx.theme().tokens.tab_bar)
            .flex()
            .relative()
            .capture_key_down(cx.listener(Files::switch_side))
            .capture_any_mouse_up(|event, window, cx| {
                // GPUI dispatches on_drop for every mouse button.
                if event.button != MouseButton::Left {
                    cx.stop_active_drag(window);
                }
            })
            .map(|surface| crate::app::grip::track(surface, Resize::drag_to))
            .on_drop(cx.listener(Files::drop_file))
            .when(stacked, |panel| panel.flex_col())
            .on_prepaint(move |bounds, window, cx| {
                if last != bounds {
                    let _ = owner.update(cx, |files, _| {
                        files.workspace.as_mut().unwrap().bounds = bounds;
                    });
                    if last.size != bounds.size {
                        window.on_next_frame(move |_, cx| {
                            let _ = owner.update(cx, |_, cx| cx.notify());
                        });
                    }
                }
            })
            .child(local)
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .min_h_0()
                    .flex_1()
                    .when(stacked, |panel| panel.pt(GAP * 0.5))
                    .when(!stacked, |panel| panel.pl(GAP * 0.5))
                    .child(panel(cx).size_full().child(remote))
                    .child(divider),
            )
    }
}
