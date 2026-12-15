use gpui_kit::{
    component::{ActiveTheme, Icon, IconName, Sizable},
    *,
};
use winsafe::{HMONITOR, POINT, co};

use super::{Workspace, window_options};

#[derive(Clone, Copy)]
pub(in crate::app) struct Placement {
    display: DisplayId,
    scale: f32,
    work: Bounds<Pixels>,
    bounds: Bounds<Pixels>,
}

pub(in crate::app) fn fit_window(bounds: Bounds<Pixels>, work: Bounds<Pixels>) -> Bounds<Pixels> {
    let size = bounds.size.max(&super::window_min_size()).min(&work.size);
    let space = work.size - size;
    let last = work.origin + point(space.width, space.height);
    Bounds::new(bounds.origin.clamp(&work.origin, &last), size)
}

impl Placement {
    fn fit(mut self, origin: Point<Pixels>) -> Self {
        self.bounds = fit_window(Bounds::new(origin, self.bounds.size), self.work);
        self
    }

    pub(super) fn cascade(window: &Window, cx: &App) -> Option<Self> {
        let display = window.display(cx)?;
        Some(
            Self {
                display: display.id(),
                scale: window.scale_factor(),
                work: display.visible_bounds(),
                bounds: window.window_bounds().get_bounds(),
            }
            .fit(window.bounds().origin + point(px(32.), px(32.))),
        )
    }

    pub(super) fn at(
        cursor: POINT,
        previous: Option<Self>,
        window: &Window,
        cx: &App,
    ) -> Option<Self> {
        // GPUI's logical display rectangles can overlap on mixed-DPI desktops.
        // Choose the monitor in physical pixels before projecting the pointer.
        let monitor = HMONITOR::MonitorFromPoint(cursor, co::MONITOR::DEFAULTTONEAREST);
        let id = DisplayId::new(monitor.ptr() as u64);
        let target = if let Some(cached) = previous.filter(|p| p.display == id) {
            cached
        } else {
            let display = cx.find_display(id)?;
            let rect = monitor.GetMonitorInfo().ok()?.rcMonitor;
            Self {
                display: id,
                scale: (rect.right - rect.left) as f32 / display.bounds().size.width.as_f32(),
                work: display.visible_bounds(),
                bounds: window.window_bounds().get_bounds(),
            }
        };
        Some(target.follow(cursor))
    }

    fn follow(self, cursor: POINT) -> Self {
        let pointer = point(
            px(cursor.x as f32 / self.scale),
            px(cursor.y as f32 / self.scale),
        );
        self.fit(pointer - point(px(80.), px(28.)))
    }

    pub(super) fn options(self) -> WindowOptions {
        WindowOptions {
            display_id: Some(self.display),
            ..window_options(WindowBounds::Windowed(self.bounds))
        }
    }

    fn in_source(self, origin: Point<Pixels>, scale: f32) -> Bounds<Pixels> {
        let ratio = self.scale / scale;
        Bounds::new(
            self.bounds.origin * ratio - origin,
            self.bounds.size.map(|length| length * ratio),
        )
    }
}

impl Workspace {
    pub(in crate::app) fn detach_preview(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        let preview = self.outgoing.as_ref()?.upgrade()?;
        let preview = preview.read(cx);
        let rect = preview
            .desktop?
            .in_source(window.bounds().origin, window.scale_factor());
        let theme = cx.theme();
        let task = &self.tabs[self.task_index(preview.drag.id)?];
        let icon = if !preview.drag.single && task.sessions.len() > 1 {
            Icon::new(IconName::PanelRight)
                .small()
                .text_color(theme.primary)
        } else {
            task.sessions[task.position(preview.drag.id)]
                .profile(cx)
                .icon(cx)
        };
        // Keep the layer free of hitboxes so WindowFromPoint still sees other
        // workspaces through it. The active drag itself paints after deferred layers.
        let caption = div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(32.))
            .max_w(rect.size.width - px(28.))
            .px_3()
            .rounded(theme.radius)
            .bg(theme.tokens.tab_active)
            .text_color(theme.tab_foreground)
            .text_sm()
            .shadow_sm()
            .child(icon)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(preview.title.clone()),
            );
        let frame = div()
            .flex_none()
            .flex()
            .items_start()
            .w(rect.size.width)
            .h(rect.size.height)
            .p(px(10.))
            .rounded(theme.radius)
            .border_2()
            .border_color(theme.primary)
            .bg(theme.primary.opacity(0.12))
            .child(caption);
        Some(
            deferred(
                anchored()
                    .position(rect.origin)
                    .snap_to_window()
                    .child(frame),
            )
            .beyond_window()
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Bounds, DisplayId, POINT, Placement, Point, point, px, size};

    #[test]
    fn dragging_left_to_a_scaled_monitor_projects_the_landing_back_to_the_source() {
        let target = Placement {
            display: DisplayId::new(2),
            scale: 1.5,
            work: Bounds::new(point(px(-1280.), px(0.)), size(px(1280.), px(690.))),
            bounds: Bounds::new(Point::default(), size(px(600.), px(480.))),
        };
        let placed = target.follow(POINT { x: -900, y: 300 });
        assert_eq!(placed.bounds.origin, point(px(-680.), px(172.)));
        let preview = placed.in_source(point(px(24.), px(60.)), 1.);
        assert_eq!(preview.origin, point(px(-1044.), px(198.)));
        assert_eq!(preview.size, size(px(900.), px(720.)));

        let mut larger = placed;
        larger.bounds.size = size(px(1800.), px(950.));
        assert_eq!(larger.follow(POINT { x: -2, y: 1078 }).bounds, target.work);
    }
}
