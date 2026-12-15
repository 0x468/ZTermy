use gpui_kit::*;
use serde::{Deserialize, Serialize};
use winsafe::{self as win, HWND, co};

use crate::app::handoff;

pub(in crate::app) const WINDOW_FILE: &str = "window.json";

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(in crate::app) struct Placement {
    bounds: Bounds<Pixels>,
    maximized: bool,
    display: Option<Anchor>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Anchor {
    uuid: [u8; 16],
    origin: Point<Pixels>,
}

#[derive(Clone, Copy)]
struct Screen {
    id: DisplayId,
    anchor: Option<Anchor>,
    work: Bounds<Pixels>,
}

impl Screen {
    fn read(display: &dyn PlatformDisplay) -> Self {
        // GPUI saves rcNormalPosition in Win32 workspace coordinates.
        let origin = display.bounds().origin;
        Self {
            id: display.id(),
            anchor: display.uuid().ok().map(|uuid| Anchor {
                uuid: uuid.into_bytes(),
                origin,
            }),
            work: Bounds::new(origin, display.visible_bounds().size),
        }
    }
}

pub(super) struct WindowTracker {
    hwnd: Option<HWND>,
    monitor: Option<(DisplayId, [u8; 16])>,
}

impl WindowTracker {
    pub fn new(window: &Window) -> Self {
        // Resolve the borrowed GPUI handle once, while its window is alive.
        let mut hwnd = None;
        if let Some(id) = handoff::native_id(window) {
            let _ = win::EnumThreadWindows(win::GetCurrentThreadId(), |candidate| {
                if candidate.ptr() as isize != id {
                    return true;
                }
                hwnd = Some(candidate);
                false
            });
        }
        Self {
            hwnd,
            monitor: None,
        }
    }

    pub fn minimized(&self) -> bool {
        self.hwnd.as_ref().is_some_and(HWND::IsIconic)
    }

    fn anchor(&mut self, scale: f32, cx: &App) -> Option<Anchor> {
        // Resolve the physical monitor before projecting to logical coordinates.
        // Only cache its identity. DPI and origin can change on the same handle.
        let monitor = self
            .hwnd
            .as_ref()?
            .MonitorFromWindow(co::MONITOR::DEFAULTTONEAREST);
        let id = DisplayId::new(monitor.ptr() as u64);
        let uuid = match self.monitor {
            Some((previous, uuid)) if previous == id => uuid,
            _ => {
                let uuid = cx.find_display(id)?.uuid().ok()?.into_bytes();
                self.monitor = Some((id, uuid));
                uuid
            }
        };
        let rect = monitor.GetMonitorInfo().ok()?.rcMonitor;
        let origin = point(px(rect.left as f32 / scale), px(rect.top as f32 / scale));
        Some(Anchor { uuid, origin })
    }

    pub fn capture(&mut self, window: &Window, cx: &App) -> Placement {
        let state = window.window_bounds();
        Placement {
            bounds: state.get_bounds(),
            maximized: matches!(state, WindowBounds::Maximized(_)),
            display: self.anchor(window.scale_factor(), cx),
        }
    }
}

impl Placement {
    pub(in crate::app) fn options(self, cx: &App) -> WindowOptions {
        let screens = cx.displays().into_iter().map(|d| Screen::read(&*d));
        self.restore(screens, || {
            cx.primary_display().as_deref().map(Screen::read)
        })
    }

    fn restore(
        self,
        mut screens: impl Iterator<Item = Screen>,
        primary: impl FnOnce() -> Option<Screen>,
    ) -> WindowOptions {
        let target = screens.find(|screen| match self.display {
            Some(saved) => screen.anchor.is_some_and(|a| a.uuid == saved.uuid),
            None => screen.work.contains(&self.bounds.center()),
        });
        let Some(screen) = target.or_else(primary) else {
            return handoff::window_options(WindowBounds::Windowed(self.bounds));
        };
        let mut bounds = self.bounds;
        if target.is_none() {
            bounds = Bounds::centered_at(screen.work.center(), bounds.size);
        } else if let Some(saved) = self.display {
            bounds.origin = screen.work.origin + (bounds.origin - saved.origin);
        }
        let bounds = handoff::fit_window(bounds, screen.work);
        let state = if self.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        };
        WindowOptions {
            display_id: Some(screen.id),
            ..handoff::window_options(state)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Anchor, Bounds, DisplayId, Placement, Screen, WindowBounds, point, px, size};

    fn screen(id: u64, uuid: u8, x: f32, width: f32) -> Screen {
        let origin = point(px(x), px(0.));
        Screen {
            id: DisplayId::new(id),
            anchor: Some(Anchor {
                uuid: [uuid; 16],
                origin,
            }),
            work: Bounds::new(origin, size(px(width), px(1040.))),
        }
    }

    #[test]
    fn mixed_dpi_overlap_uses_the_saved_display_with_its_current_handle() {
        let primary = screen(1, 1, 0., 1920.);
        // A 150% screen starts at physical x=1920, logical x=1280.
        let secondary = screen(7, 2, 1280., 1280.);
        let saved = Placement {
            bounds: Bounds::new(point(px(1344.), px(90.)), size(px(720.), px(512.))),
            maximized: false,
            display: secondary.anchor,
        };
        let options = saved.restore([primary, secondary].into_iter(), || Some(primary));
        assert_eq!(options.display_id, Some(secondary.id));
        assert_eq!(options.window_bounds.unwrap().get_bounds(), saved.bounds);
    }

    #[test]
    fn repositioned_display_retains_offset_and_keeps_the_restore_rect_in_view() {
        let saved = Placement {
            bounds: Bounds::new(point(px(2000.), px(720.)), size(px(720.), px(512.))),
            maximized: true,
            display: screen(2, 2, 1920., 1920.).anchor,
        };
        let left = screen(9, 2, -1280., 1280.);
        let options = saved.restore([left].into_iter(), || None);
        assert_eq!(options.display_id, Some(left.id));
        let Some(WindowBounds::Maximized(bounds)) = options.window_bounds else {
            panic!("lost maximization");
        };
        assert_eq!(bounds.origin, point(px(-1200.), px(528.)));
        assert_eq!(bounds.size, saved.bounds.size);
    }

    #[test]
    fn unplugging_the_display_recenters_without_resetting_the_size() {
        let primary = screen(1, 1, 0., 1920.);
        let saved = Placement {
            bounds: Bounds::new(point(px(-1000.), px(90.)), size(px(720.), px(512.))),
            maximized: false,
            display: screen(2, 2, -1280., 1280.).anchor,
        };
        let options = saved.restore([primary].into_iter(), || Some(primary));
        assert_eq!(options.display_id, Some(primary.id));
        let bounds = options.window_bounds.unwrap().get_bounds();
        assert_eq!(bounds.center(), primary.work.center());
        assert_eq!(bounds.size, saved.bounds.size);
    }
}
