mod drag;

use gpui_kit::{
    component::{TitleBar, WindowExt},
    *,
};
use raw_window_handle::RawWindowHandle;

use super::{TaskTab, Workspace, tab_order::DraggedTab, theme, workbench::Destination};

pub(super) fn window_options(bounds: WindowBounds) -> WindowOptions {
    WindowOptions {
        show: false,
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(455.), px(420.))),
        ..TitleBar::window_options()
    }
}

pub(super) fn prepare_window(window: &mut Window, cx: &mut App) {
    theme::sync_appearance(window, cx);
    window
        .observe_window_appearance(theme::sync_appearance)
        .detach();
    window.activate_window();
}

pub(super) fn native_id(window: &Window) -> Option<isize> {
    let RawWindowHandle::Win32(handle) = raw_window_handle::HasWindowHandle::window_handle(window)
        .ok()?
        .as_raw()
    else {
        return None;
    };
    Some(handle.hwnd.get())
}

enum Landing {
    Tab(usize),
    Split(Destination),
}

struct Source {
    handle: AnyWindowHandle,
    drag: DraggedTab,
}

impl Source {
    fn take(self, cx: &mut App, standalone: bool) -> Option<TaskTab> {
        self.handle
            .update(cx, |_, window, cx| {
                self.drag
                    .owner
                    .update(cx, |from, cx| {
                        if window.has_active_dialog(cx)
                            || (standalone && !self.drag.single && from.tabs.len() == 1)
                        {
                            return None;
                        }
                        from.release_task(&self.drag, window, cx)
                    })
                    .ok()
                    .flatten()
            })
            .ok()
            .flatten()
    }
}

impl Workspace {
    pub(super) fn detach_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let drag = DraggedTab::new(self.tabs[index].current().id(), false, cx);
        self.open_detached(drag, point(px(112.), px(60.)), window, cx);
    }

    fn movable_task(&self, drag: &DraggedTab, cx: &App) -> Option<usize> {
        let index = self.task_index(drag.id)?;
        let task = &self.tabs[index];
        (task.movable(cx) && (!drag.single || (index == self.active && task.sessions.len() > 1)))
            .then_some(index)
    }

    fn open_detached(
        &self,
        drag: DraggedTab,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (!drag.single && self.tabs.len() == 1)
            || self.movable_task(&drag, cx).is_none()
            || window.has_active_dialog(cx)
        {
            return;
        }
        let source = Source {
            handle: window.window_handle(),
            drag,
        };
        let shared = self.shared.clone();
        let cursor = window.bounds().origin + at;
        let mut bounds = window.bounds();
        bounds.origin = cursor - point(px(80.), px(28.));
        if let Some(display) = cx
            .displays()
            .iter()
            .find(|d| d.bounds().contains(&cursor))
            .cloned()
            .or_else(|| window.display(cx))
        {
            let screen = display.bounds();
            bounds.size.width = bounds.size.width.min(screen.size.width);
            bounds.size.height = bounds.size.height.min(screen.size.height);
            bounds.origin.x = bounds
                .origin
                .x
                .clamp(screen.left(), screen.right() - bounds.size.width);
            bounds.origin.y = bounds
                .origin
                .y
                .clamp(screen.top(), screen.bottom() - bounds.size.height);
        }
        let options = window_options(WindowBounds::Windowed(bounds));
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            // The OS window exists before we remove anything from the source.
            let moved = source.take(cx, true);
            prepare_window(window, cx);
            cx.new(|cx| {
                let mut to = Self::shell(shared, window, cx);
                if let Some(task) = moved {
                    to.receive_task(task, Landing::Tab(0), window, cx);
                } else {
                    to.add(window, cx);
                    window.remove_window();
                }
                to
            })
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(err) = opening.await {
                let _ = cx.update(|window, cx| {
                    window.push_notification(format!("打开窗口失败 · {err}"), cx)
                });
            }
        })
        .detach();
    }

    fn release_task(
        &mut self,
        drag: &DraggedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TaskTab> {
        let index = self.movable_task(drag, cx)?;
        self.hovered_tab = None;
        self.hold_tab_slots = false;
        Some(if drag.single {
            let leaf = self.take_pane(drag.id, window, cx);
            TaskTab::new(leaf, self.shared.defaults.get())
        } else {
            self.take_group(index, window, cx)
        })
    }

    fn receive_task(
        &mut self,
        mut task: TaskTab,
        landing: Landing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_tab_name(window, cx);
        if let Some(old) = self.tabs.get(self.active) {
            old.current().deactivate(window, cx);
        }
        self.assign_numbers(&mut task.sessions);
        for session in &mut task.sessions {
            session.move_to_window(window, cx);
        }
        match landing {
            Landing::Tab(index) => {
                task.sync_panel(window, cx);
                self.tabs.insert(index, task);
                self.active = index;
                self.finish_move(window, cx);
            }
            Landing::Split(dest) => {
                self.active = dest.dest;
                self.attach(task, dest.target, dest.edge, window, cx);
            }
        }
    }
}
