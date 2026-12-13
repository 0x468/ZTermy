use std::ops::Range;

use alacritty_terminal::{
    term::cell::Flags,
    vte::ansi::{Color, NamedColor},
};
use gpui_kit::{component::ActiveTheme, *};
use ztermy::terminal::palette;

use super::{Terminal, paint};

#[derive(Default)]
pub(super) struct Composition {
    text: SharedString,
    selection: Range<usize>,
    anchor: Option<Bounds<Pixels>>,
}

impl Composition {
    pub(super) fn active(&self) -> bool {
        !self.text.is_empty()
    }
}

// Platform ranges use UTF-16. Shaping and slicing use UTF-8 byte boundaries.
fn boundary(text: &str, offset: usize) -> (usize, usize) {
    let mut units = 0;
    for (byte, ch) in text.char_indices() {
        if units >= offset {
            return (byte, units);
        }
        units += ch.len_utf16();
    }
    (text.len(), units)
}

struct Preview {
    line: ShapedLine,
    origin: Point<Pixels>,
    clip: Bounds<Pixels>,
    foreground: Hsla,
}

impl Preview {
    fn range_bounds(&self, range: Range<usize>) -> Bounds<Pixels> {
        let x = |offset| {
            let (byte, _) = boundary(&self.line.text, offset);
            (self.origin.x + self.line.x_for_index(byte))
                .clamp(self.clip.left(), self.clip.right() - px(1.))
        };
        let start = x(range.start);
        let end = x(range.end);
        Bounds::new(
            point(start.min(end), self.origin.y),
            size((end - start).abs().max(px(1.)), self.clip.size.height),
        )
    }
}

impl Terminal {
    fn preview(&self, window: &mut Window, cx: &App) -> Option<Preview> {
        if !self.ime.active() {
            return None;
        }
        let foreground = paint::ink(palette::resolve(
            Color::Named(NamedColor::Foreground),
            self.screen.term.colors(),
        ));
        let text = &self.ime.text;
        let line = window.text_system().shape_line(
            text.clone(),
            self.geometry.font_size,
            &[paint::text_run(
                &cx.theme().mono_font_family,
                text.len(),
                foreground,
                Flags::UNDERLINE,
            )],
            None,
        );
        let area = self.geometry.area;
        let caret = self.input_cell_bounds();
        let width = (line.width + px(1.)).min(area.size.width);
        let left = caret.left().min(area.right() - width);
        let (byte, _) = boundary(text, self.ime.selection.end);
        let scroll = (line.x_for_index(byte) + px(1.) - width).max(px(0.));
        let clip = Bounds::new(point(left, caret.top()), size(width, caret.size.height));
        Some(Preview {
            line,
            origin: point(left - scroll, caret.top()),
            clip,
            foreground,
        })
    }

    pub(super) fn paint_composition(
        &mut self,
        background: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(preview) = self.preview(window, cx) else {
            return;
        };
        let selection = preview.range_bounds(self.ime.selection.clone());
        let end = self.ime.selection.end;
        let caret = preview.range_bounds(end..end);
        window.with_content_mask(
            Some(ContentMask {
                bounds: preview.clip,
            }),
            |window| {
                window.paint_quad(fill(preview.clip, background));
                if !self.ime.selection.is_empty() {
                    window.paint_quad(fill(selection, preview.foreground.opacity(0.24)));
                }
                let _ = preview.line.paint(
                    preview.origin,
                    preview.clip.size.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
                window.paint_quad(fill(caret, preview.foreground));
            },
        );
        // GPUI anchors a single marked line at its first visible character.
        let anchor = preview.range_bounds(0..0);
        if self.ime.anchor != Some(anchor) {
            self.ime.anchor = Some(anchor);
            window.invalidate_character_coordinates();
        }
    }
}

impl EntityInputHandler for Terminal {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let (first, start) = boundary(&self.ime.text, range.start);
        let (last, end) = boundary(&self.ime.text, range.end.max(range.start));
        *adjusted = Some(start..end);
        Some(self.ime.text[first..last].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.ime.selection.clone(),
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.ime
            .active()
            .then(|| 0..self.ime.text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.ime.active() {
            self.ime = Composition::default();
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unmark_text(window, cx);
        // Windows can still call the last painted handler after focus has moved.
        if !text.is_empty() && self.focus.is_focused(window) {
            self.send(text.as_bytes().to_vec(), cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() || !self.focus.is_focused(window) {
            self.unmark_text(window, cx);
            return;
        }
        self.cancel_image_paste(cx);
        self.reveal_input(cx);
        self.ime.text = text.into();
        self.ime.selection = selected.unwrap_or_else(|| {
            let end = text.encode_utf16().count();
            end..end
        });
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(match self.preview(window, cx) {
            Some(preview) => preview.range_bounds(range),
            None => self.input_cell_bounds(),
        })
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus.is_focused(window) {
            self.paste_clipboard(item, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Terminal;
    use alacritty_terminal::grid::Scroll;
    use gpui_kit::{EntityInputHandler, TestAppContext, px, size, test::TestWindowExt};
    use tokio::sync::mpsc;
    use ztermy::terminal::GridSize;

    #[gpui_kit::test]
    fn first_candidate_uses_the_live_row_before_the_ime_sends_text(cx: &mut TestAppContext) {
        cx.update(crate::app::theme::init);
        let (input, _commands) = mpsc::unbounded_channel();
        let (_output, packets) = mpsc::channel(1);
        let (terminal, ui) = cx.add_window_view(|window, cx| {
            Terminal::new(input, packets, GridSize::new(30, 6), window, cx)
        });
        ui.simulate_resize(size(px(220.), px(160.)));
        ui.update(|window, cx| {
            window.focus(&terminal.read(cx).focus.clone(), cx);
            window.render_frame(cx);
            terminal.update(cx, |view, cx| {
                view.screen.feed(&b"history\r\n".repeat(36), |_| {});
                let area = view.geometry.area;
                let live = view.bounds_for_range(0..0, area, window, cx).unwrap();
                view.screen.term.scroll_display(Scroll::Delta(8));
                let first = view.bounds_for_range(0..0, area, window, cx).unwrap();
                assert_eq!(view.screen.term.grid().display_offset(), 8);
                assert_eq!(first, live);
                view.replace_and_mark_text_in_range(None, "n", None, window, cx);
                assert_eq!(view.screen.term.grid().display_offset(), 0);
            });
        });
    }

    #[gpui_kit::test]
    fn composition_at_the_margin_keeps_its_text_and_active_caret_in_view(cx: &mut TestAppContext) {
        cx.update(crate::app::theme::init);
        let (input, _commands) = mpsc::unbounded_channel();
        let (_output, packets) = mpsc::channel(1);
        let (terminal, ui) = cx.add_window_view(|window, cx| {
            Terminal::new(input, packets, GridSize::new(30, 6), window, cx)
        });
        ui.simulate_resize(size(px(220.), px(160.)));
        ui.update(|window, cx| {
            window.focus(&terminal.read(cx).focus.clone(), cx);
            window.render_frame(cx);
            terminal.update(cx, |view, cx| {
                view.screen.feed(b"\x1b[?25l\x1b[999G", |_| {});
                view.replace_and_mark_text_in_range(None, "ni'hao", None, window, cx);
            });
            window.render_frame(cx);
            terminal.update(cx, |view, cx| {
                let area = view.geometry.area;
                let preedit = view.bounds_for_range(0..6, area, window, cx).unwrap();
                let caret = view.bounds_for_range(6..6, area, window, cx).unwrap();
                assert!(preedit.left() < view.input_cell_bounds().left());
                assert!(preedit.size.width > view.geometry.width * 5.);
                assert!(caret.right() <= area.right());
                let anchor = view.bounds_for_range(0..0, area, window, cx);
                assert_eq!(view.ime.anchor, anchor);

                let text = "拼".repeat(80) + "𠮷";
                view.replace_and_mark_text_in_range(None, &text, Some(2..2), window, cx);
                let start = view.bounds_for_range(0..0, area, window, cx).unwrap();
                let early = view.bounds_for_range(2..2, area, window, cx).unwrap();
                assert!(early.left() > start.left() && early.right() < area.right());
                view.replace_and_mark_text_in_range(None, &text, None, window, cx);
                let end = view.bounds_for_range(82..82, area, window, cx).unwrap();
                assert_eq!(end.right(), area.right());
                let mut adjusted = None;
                assert_eq!(
                    view.text_for_range(80..81, &mut adjusted, window, cx)
                        .as_deref(),
                    Some("𠮷")
                );
                assert_eq!(adjusted, Some(80..82));
            });
        });
    }
}
