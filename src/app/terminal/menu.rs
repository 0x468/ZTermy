use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Point as CellPoint, Side},
    selection::{Selection, SelectionType},
};
use gpui_kit::{
    component::{
        Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
    },
    *,
};

use super::{FontSize, State, Terminal, preferences};
use crate::app::{dialog::dismiss_on_resize, settings::RightClick};

actions!(terminal, [CopySelection, Paste, SelectAll, Find]);

impl Terminal {
    pub(in crate::app) fn bind_keys(cx: &mut App) {
        cx.bind_keys([
            // Kit's root dispatches actions before raw key events. Let the
            // focused terminal encode these keys, including repeated presses.
            KeyBinding::new("tab", NoAction, Some("Terminal")),
            KeyBinding::new("shift-tab", NoAction, Some("Terminal")),
            KeyBinding::new("ctrl-c", NoAction, Some("Terminal")),
            KeyBinding::new("ctrl-shift-c", CopySelection, Some("Terminal")),
            KeyBinding::new("shift-insert", Paste, Some("Terminal")).without_repeat(),
            KeyBinding::new("ctrl-shift-v", Paste, Some("Terminal")).without_repeat(),
            KeyBinding::new("ctrl-shift-f", Find, Some("Terminal")),
        ]);
    }

    pub(super) fn has_selection(&self) -> bool {
        let term = &self.screen.term;
        term.selection
            .as_ref()
            .and_then(|s| s.to_range(term))
            .is_some()
    }

    pub(super) fn copy_and_finish(&mut self, cx: &mut Context<Self>) {
        if self.copy_selection(cx) && preferences(cx).clear_after_copy {
            self.pointer.cancel_selection_drag();
            self.screen.term.selection = None;
            cx.notify();
        }
    }

    fn paste_from_system(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard() {
            self.paste_clipboard(item, cx);
        }
    }

    pub(super) fn right_click(&mut self, cx: &mut Context<Self>) {
        let mode = preferences(cx).right_click;
        if mode == RightClick::Menu {
            return;
        }
        // Even a selection over blank cells must not paste the previous clipboard.
        if self.has_selection() {
            self.copy_and_finish(cx);
        } else if mode == RightClick::CopyOrPaste && !matches!(self.state, State::Ended) {
            self.paste_from_system(cx);
        } else {
            return;
        }
        cx.stop_propagation();
    }

    pub(super) fn with_menu(&self, surface: Stateful<Div>, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.entity();
        let focus = self.focus.clone();
        surface
            .on_action(cx.listener(|view, _: &CopySelection, _, cx| {
                view.copy_and_finish(cx);
            }))
            .on_action(cx.listener(|view, _: &Paste, _, cx| {
                view.paste_from_system(cx);
            }))
            .on_action(cx.listener(|view, _: &Find, window, cx| view.open_find(window, cx)))
            .on_action(cx.listener(|view, _: &SelectAll, _, cx| {
                let term = &mut view.screen.term;
                let mut selection = Selection::new(
                    SelectionType::Simple,
                    CellPoint::new(term.topmost_line(), Column(0)),
                    Side::Left,
                );
                selection.update(
                    CellPoint::new(term.bottommost_line(), term.last_column()),
                    Side::Right,
                );
                term.selection = Some(selection);
                cx.notify();
            }))
            .context_menu(move |menu, window, cx| {
                dismiss_on_resize(focus.clone(), window, cx);
                let view = owner.read(cx);
                let menu = menu
                    .action_context(focus.clone())
                    .menu_with_enable("复制", Box::new(CopySelection), view.has_selection())
                    .menu_with_disabled("粘贴", Box::new(Paste), matches!(view.state, State::Ended))
                    .separator()
                    .menu("全选", Box::new(SelectAll))
                    .menu("查找", Box::new(Find));
                Self::zoom_menu(menu, Some(owner.clone()), cx)
            })
            .occlude(true)
            .into_any_element()
    }

    pub(in crate::app) fn zoom_menu(
        menu: PopupMenu,
        terminal: Option<Entity<Self>>,
        cx: &App,
    ) -> PopupMenu {
        let Some(terminal) = terminal else {
            return menu;
        };
        let default = preferences(cx).font_size.value();
        let controls = PopupMenuItem::element(move |_, cx| {
            let size = terminal.read(cx).font_size(cx);
            let button = |id: &'static str, label: &'static str, step: i32| {
                let owner = terminal.clone();
                Button::new(id)
                    .small()
                    .ghost()
                    .tab_stop(false)
                    .accessibility_label(label)
                    .disabled(step != 0 && FontSize::from(size.value() + step) == size)
                    .on_click(move |_, window, cx| {
                        // Keep the popup open for repeated adjustments.
                        cx.stop_propagation();
                        owner.update(cx, |view, cx| view.zoom(step, cx));
                        window.refresh();
                    })
            };
            div()
                .flex()
                .flex_1()
                .items_center()
                .child(div().flex_1().mr_3().child("终端字号"))
                .child(
                    button("zoom-out", "缩小字号", -1)
                        .icon(IconName::Minus)
                        .tooltip("缩小字号 · Ctrl+-"),
                )
                .child(
                    button("zoom-reset", "重置字号", 0)
                        .px_0()
                        .w(px(36.))
                        .flex_none()
                        .label(size.value().to_string())
                        .tooltip(format!("重置字号为 {default} · Ctrl+0")),
                )
                .child(
                    button("zoom-in", "放大字号", 1)
                        .icon(IconName::Plus)
                        .tooltip("放大字号 · Ctrl+="),
                )
        })
        .accessibility_label("终端字号");
        menu.separator().item(controls)
    }
}
