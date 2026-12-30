use gpui_kit::{
    component::{
        WindowExt,
        dialog::{Dialog, DialogId},
        menu::PopupMenu,
    },
    *,
};

use super::Workspace;

// Resizing can unmount a menu trigger before Kit can restore focus.
pub(super) fn dismiss_on_resize(
    focus: FocusHandle,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) {
    let resize = cx.observe_window_bounds(window, move |menu, window, cx| {
        if menu.focus_handle(cx).is_focused(window) {
            cx.emit(DismissEvent);
            window.focus(&focus, cx);
        }
    });
    cx.on_release(move |_, _| drop(resize)).detach();
}

impl Workspace {
    pub(super) fn workspace_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    ) -> DialogId {
        self.prepare_overlay(window, cx);
        let restore = self.dialog_return(window, cx);
        window.open_dialog(cx, move |dialog, window, cx| {
            build(dialog, window, cx).on_close(restore.clone())
        })
    }

    pub(super) fn dialog_return(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + Clone + 'static {
        let current = self.tabs[self.active].current();
        let original = current.id();
        let from_terminal = current
            .terminal_view(cx)
            .is_some_and(|term| term.read(cx).owns_focus(window, cx));
        let connecting = current
            .ssh()
            .is_some_and(|pane| pane.read(cx).pending.is_some());
        let owner = cx.weak_entity();
        // Kit restores the original focus unless the session or its input disappeared.
        move |_, window, cx| {
            let owner = owner.clone();
            window.defer(cx, move |window, cx| {
                let _ = owner.update(cx, |workspace, cx| {
                    let current = workspace.tabs[workspace.active].current();
                    if current.id() != original {
                        current.activate(window, cx);
                    } else if connecting
                        && let Some(pane) = current.ssh()
                        && pane.read(cx).pending.is_none()
                    {
                        pane.update(cx, |pane, cx| pane.focus_after_login(window, cx));
                    } else if from_terminal
                        && current.end_reason(cx).is_some()
                        && let Some(term) = current.terminal_view(cx)
                        && !term.read(cx).owns_focus(window, cx)
                    {
                        window.focus(&term.focus_handle(cx), cx);
                    }
                    workspace.read_current(window, cx);
                });
            });
        }
    }
}
