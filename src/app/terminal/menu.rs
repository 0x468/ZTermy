use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Point as CellPoint, Side},
    selection::{Selection, SelectionType},
};
use gpui_kit::{component::menu::ContextMenuExt, *};

use super::{State, Terminal};
use crate::app::dialog::dismiss_on_resize;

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
            KeyBinding::new("ctrl-shift-v", Paste, Some("Terminal")),
            KeyBinding::new("ctrl-shift-f", Find, Some("Terminal")),
        ]);
    }

    pub(super) fn with_menu(&self, surface: Stateful<Div>, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.entity();
        let focus = self.focus.clone();
        surface
            .on_action(cx.listener(|view, _: &CopySelection, _, cx| {
                view.copy_selection(cx);
            }))
            .on_action(cx.listener(|view, _: &Paste, _, cx| {
                if let Some(item) = cx.read_from_clipboard() {
                    view.paste_clipboard(item, cx);
                }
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
                let term = &view.screen.term;
                let selected = term
                    .selection
                    .as_ref()
                    .and_then(|s| s.to_range(term))
                    .is_some();
                menu.action_context(focus.clone())
                    .menu_with_enable("复制", Box::new(CopySelection), selected)
                    .menu_with_disabled("粘贴", Box::new(Paste), matches!(view.state, State::Ended))
                    .separator()
                    .menu("全选", Box::new(SelectAll))
                    .menu("查找", Box::new(Find))
            })
            .occlude(true)
            .into_any_element()
    }
}
