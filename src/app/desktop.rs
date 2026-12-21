//! Windows workspace integration. One icon owns the set of hidden windows.
use std::sync::Arc;

use gpui_kit::*;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};
use winsafe::{self as win, HWND, HwndPlace, co};

use super::{Workspace, handoff, settings, theme};

pub(super) fn handle(window: &Window) -> Option<HWND> {
    let id = handoff::native_id(window)?;
    let mut hwnd = None;
    let _ = win::EnumThreadWindows(win::GetCurrentThreadId(), |candidate| {
        if candidate.ptr() as isize != id {
            return true;
        }
        hwnd = Some(candidate);
        false
    });
    hwnd
}

pub(super) fn pin(window: &mut Window, enabled: bool, cx: &mut App) {
    let place = if enabled {
        co::HWND_PLACE::TOPMOST
    } else {
        co::HWND_PLACE::NOTOPMOST
    };
    if let Some(hwnd) = handle(window)
        && hwnd
            .SetWindowPos(
                HwndPlace::Place(place),
                Default::default(),
                Default::default(),
                co::SWP::NOSIZE | co::SWP::NOMOVE | co::SWP::NOACTIVATE,
            )
            .is_err()
    {
        theme::warn::<Tray>("无法更改窗口置顶状态", window, cx);
    }
}

pub(super) fn pin_all(window: &mut Window, cx: &mut App) {
    let enabled = settings::preferences(cx).always_on_top;
    pin(window, enabled, cx);
    for other in cx.windows() {
        if other != window.window_handle() {
            let _ = other.update(cx, |_, window, cx| pin(window, enabled, cx));
        }
    }
}

#[derive(Default)]
struct Tray {
    icon: Option<TrayIcon>,
    hidden: Vec<(AnyWindowHandle, WeakEntity<Workspace>)>,
}
impl Global for Tray {}

fn icon() -> anyhow::Result<TrayIcon> {
    let show = MenuItem::with_id("show", "显示窗口", true, None);
    let close = MenuItem::with_id("close", "关闭后台窗口", true, None);
    Ok(TrayIconBuilder::new()
        .with_icon(Icon::from_resource(1, Some((32, 32)))?)
        .with_tooltip("ztermy")
        .with_menu(Box::new(Menu::with_items(&[&show, &close])?))
        .with_menu_on_left_click(false)
        .build()?)
}

fn install(cx: &mut App) {
    cx.set_global(Tray::default());
    let (send, mut events) = tokio::sync::mpsc::unbounded_channel();
    let click = send.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = click.send(false);
        }
    }));
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        let _ = send.send(event.id == "close");
    })));
    cx.spawn(async move |cx| {
        while let Some(close) = events.recv().await {
            cx.update(|cx| restore(close, cx));
        }
    })
    .detach();
    cx.on_window_closed(|cx, _| {
        let windows = cx.windows();
        let tray = cx.global_mut::<Tray>();
        tray.hidden.retain(|(handle, _)| windows.contains(handle));
        if tray.hidden.is_empty() {
            tray.icon = None;
        }
    })
    .detach();
}

pub(super) fn hide(window: &mut Window, cx: &mut Context<Workspace>) {
    let Some(hwnd) = handle(window) else { return };
    if !cx.has_global::<Tray>() {
        install(cx);
    }
    let owner = cx.weak_entity();
    let tray = cx.global_mut::<Tray>();
    if tray.icon.is_none() {
        let Ok(icon) = icon() else {
            theme::warn::<Tray>("无法创建托盘图标，窗口保持打开", window, cx);
            return;
        };
        tray.icon = Some(icon);
    }
    let id = window.window_handle();
    if !tray.hidden.iter().any(|(handle, _)| *handle == id) {
        tray.hidden.push((id, owner));
        hwnd.ShowWindow(co::SW::HIDE);
    }
}

pub(super) fn restore(close: bool, cx: &mut App) {
    if !cx.has_global::<Tray>() {
        return;
    }
    let tray = cx.global_mut::<Tray>();
    tray.icon = None;
    for (id, owner) in std::mem::take(&mut tray.hidden) {
        let _ = id.update(cx, |_, window, cx| {
            if let Some(hwnd) = handle(window) {
                hwnd.ShowWindow(co::SW::SHOW);
            }
            window.activate_window();
            if close {
                let _ = owner.update(cx, |view, cx| {
                    if view.confirm_window_exit(window, cx) {
                        window.remove_window();
                    }
                });
            }
        });
    }
}
