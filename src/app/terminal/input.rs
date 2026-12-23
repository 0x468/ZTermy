mod keyboard;

use alacritty_terminal::term::TermMode;
use gpui_kit::{component::WindowExt, *};

use super::{Terminal, image_paste::clipboard_image};

pub(super) fn cursor_key(final_byte: u8, app_cursor: bool) -> [u8; 3] {
    [0x1b, if app_cursor { b'O' } else { b'[' }, final_byte]
}

impl Terminal {
    pub(super) fn path_target(&self) -> Option<&super::Remote> {
        let mode = self.screen.term.mode();
        self.remote.as_ref().filter(|remote| {
            !remote.connection.is_closed()
                && !self.input.is_closed()
                && !self.ime.active()
                && mode.contains(TermMode::BRACKETED_PASTE)
                && !mode.intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
        })
    }

    pub(in crate::app) fn path_drop_area(&self) -> Option<Bounds<Pixels>> {
        self.path_target()
            .map(|_| self.geometry.area.dilate(super::paint::PADDING))
    }

    pub(super) fn drop_path(
        &mut self,
        drag: &crate::app::files::DraggedPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if drag.target == cx.weak_entity()
            && let Some(argument) = drag.argument(window, cx)
        {
            self.insert_path(argument, window, cx);
        }
    }

    pub(in crate::app) fn insert_path(
        &mut self,
        argument: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.path_target().is_none() || !self.send(self.screen.paste(argument).into_bytes(), cx)
        {
            window.push_notification("当前终端无法插入路径，可复制为 Shell 参数", cx);
            return false;
        }
        self.focus_body(window, cx);
        true
    }

    pub(super) fn copy_selection(&self, cx: &mut App) -> bool {
        if let Some(text) = self
            .screen
            .term
            .selection_to_string()
            .filter(|s| !s.is_empty())
        {
            return cx.try_write_to_clipboard(ClipboardItem::new_string(text));
        }
        false
    }

    pub(super) fn key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ime.active() {
            return;
        }
        let key = &ev.keystroke;
        let control = key.modifiers == Modifiers::control();
        let control_shift = key.modifiers == Modifiers::control_shift();
        match key.key.as_str() {
            "insert" if control && (self.has_selection() || ev.is_held) => {
                if !ev.is_held {
                    self.copy_and_finish(cx);
                }
            }
            _ if let Some(scroll) = self.history_key(key) => {
                self.history.read(cx).discard_request();
                self.jump_history(scroll);
                cx.notify();
            }
            "e" if control_shift => {
                if !ev.is_held && self.has_remote_files() {
                    let path = self.screen.selected_path();
                    if path.is_some() {
                        // A later round trip should restore the filter, not locate this file again.
                        self.screen.term.selection = None;
                        cx.notify();
                    }
                    cx.emit(super::OpenFiles(path));
                }
            }
            // Inserting from a file row moves focus here before Enter is released.
            "enter" if control && ev.is_held && self.remote.is_some() => {}
            "=" | "+" if control => self.zoom(1, cx),
            "-" if control => self.zoom(-1, cx),
            "0" if control => self.zoom(0, cx),
            "f3" if control_shift => self.open_find(window, cx),
            "v" if key.modifiers == Modifiers::alt()
                && self.has_remote_files()
                && let Some(image) = cx.read_from_clipboard().and_then(clipboard_image) =>
            {
                if !ev.is_held {
                    self.paste_image(image, cx);
                }
            }
            _ => {
                let Some(bytes) = keyboard::sequence(
                    key,
                    *self.screen.term.mode(),
                    cx.keyboard_mapper().as_ref(),
                ) else {
                    return;
                };
                self.send(bytes, cx);
            }
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}
