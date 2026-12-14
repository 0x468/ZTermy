use super::{EditorState, SourceLocation, view};
use gpui_kit::{
    Context, Entity, IntoElement, Render, Styled, TestAppContext, Window, component::input::Editor,
    px, test::TestWindowExt,
};

struct Document(Entity<EditorState>);

impl Render for Document {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Editor::new(&self.0).w(px(360.)).h(px(220.))
    }
}

#[gpui_kit::test]
fn opening_a_diagnostic_reveals_the_exact_character_without_changing_the_document(
    cx: &mut TestAppContext,
) {
    cx.update(crate::app::theme::init);
    let prefix = "earlier\n".repeat(400) + &"x".repeat(120) + "中🎵";
    let text = format!("{prefix}target\nlast");
    let (doc, ui) = cx.add_window_view(|window, cx| {
        Document(view::new_input(
            text.clone(),
            Some(SourceLocation {
                line: 401,
                column: 123,
            }),
            window,
            cx,
        ))
    });
    ui.update(|window, cx| {
        window.render_frame(cx);
        let state = doc.read(cx).0.read(cx);
        assert_eq!(state.cursor(), prefix.len());
        let caret = state.prepaint_caret_geometry().unwrap();
        assert!(
            caret
                .input_bounds()
                .contains(&caret.cursor_bounds().center()),
            "input {:?} caret {:?} scroll {:?}",
            caret.input_bounds(),
            caret.cursor_bounds(),
            state.scroll_offset()
        );
        assert_eq!(state.text().to_string(), text);
    });
}

#[gpui_kit::test]
fn stale_diagnostic_stays_on_the_last_available_line(cx: &mut TestAppContext) {
    cx.update(crate::app::theme::init);
    cx.add_empty_window().update(|window, cx| {
        for (text, line, column, expected) in [
            ("a\n中文", 500, 2, "a\n中".len()),
            ("a\n中文", 1, 99, 1),
            ("", 500, 99, 0),
        ] {
            let input = view::new_input(
                text.into(),
                Some(SourceLocation { line, column }),
                window,
                cx,
            );
            assert_eq!(input.read(cx).cursor(), expected);
        }
    });
}
