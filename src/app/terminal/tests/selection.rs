use gpui_kit::{
    ClipboardItem, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point,
    test::TestWindowExt,
};
use tokio::sync::mpsc;

use super::{Terminal, focus_terminal, terminal_window};
use crate::app::{settings::Preferences, terminal::paint::Geometry};

fn selection_window(
    cx: &mut TestAppContext,
    output: impl FnOnce(u16) -> String,
) -> (Entity<Terminal>, &mut VisualTestContext, Geometry, f32) {
    let (input, _commands) = mpsc::unbounded_channel();
    let (_output, packets) = mpsc::channel(1);
    let (view, ui) = terminal_window(cx, input, packets);
    let (geometry, columns) = ui.update(|window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, _| {
            let cols = view.screen.size().cols;
            view.screen.feed(output(cols).as_bytes(), |_| {});
            (view.geometry, f32::from(cols))
        })
    });
    (view, ui, geometry, columns)
}

fn copy(ui: &mut VisualTestContext) -> String {
    ui.simulate_keystrokes("ctrl-shift-c");
    clipboard(ui)
}

fn clipboard(ui: &mut VisualTestContext) -> String {
    ui.read_from_clipboard().unwrap().text().unwrap()
}

#[gpui_kit::test]
fn copy_on_select_only_copies_completed_drags_on_release(cx: &mut TestAppContext) {
    let (view, ui, geometry, _) = selection_window(cx, |_| "a界bc".into());
    let focus = focus_terminal(&view, ui);
    let at = |x| geometry.area.origin + point(geometry.width * x, geometry.height * 0.5);
    let plain = Modifiers::default();
    let left = MouseButton::Left;
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("keep".into())));
    ui.simulate_mouse_down(at(0.1), left, plain);
    ui.simulate_mouse_up(at(2.9), left, plain);
    assert_eq!(clipboard(ui), "keep");

    ui.update(|_, cx| cx.global_mut::<Preferences>().copy_on_select = true);
    ui.simulate_mouse_down(at(0.1), left, plain);
    ui.simulate_mouse_move(at(2.9), left, plain);
    assert_eq!(clipboard(ui), "keep");
    ui.simulate_mouse_up(at(3.9), left, plain);
    assert_eq!(clipboard(ui), "a界b");
    assert!(view.read_with(ui, |view, _| view.screen.term.selection.is_some()));

    ui.simulate_click(at(4.1), plain);
    assert_eq!(clipboard(ui), "a界b");
    ui.simulate_mouse_down(at(3.1), left, plain);
    ui.simulate_mouse_move(at(4.9), left, plain);
    ui.update(|window, cx| {
        window.blur(cx);
        window.render_frame(cx);
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    ui.simulate_mouse_up(at(4.9), left, plain);
    assert_eq!(clipboard(ui), "a界b");
}

#[gpui_kit::test]
fn copy_on_select_respects_mouse_reporting_unless_shift_was_held_at_press(cx: &mut TestAppContext) {
    let (view, ui, geometry, _) = selection_window(cx, |_| "abc\x1b[?1003h\x1b[?1006h".into());
    focus_terminal(&view, ui);
    ui.update(|_, cx| cx.global_mut::<Preferences>().copy_on_select = true);
    let at = |x| geometry.area.origin + point(geometry.width * x, geometry.height * 0.5);
    let plain = Modifiers::default();
    let left = MouseButton::Left;
    ui.simulate_mouse_down(at(0.1), left, Modifiers::shift());
    ui.simulate_mouse_up(at(1.9), left, plain);
    assert_eq!(clipboard(ui), "ab");
    ui.simulate_mouse_down(at(1.1), left, plain);
    ui.simulate_mouse_move(at(2.9), left, Modifiers::shift());
    ui.simulate_mouse_up(at(2.9), left, Modifiers::shift());
    assert_eq!(clipboard(ui), "ab");
}

#[gpui_kit::test]
fn drag_uses_the_glyph_midpoint_in_both_directions_and_across_rows(cx: &mut TestAppContext) {
    let (view, ui, geometry, _) = selection_window(cx, |_| "a界b\u{301}c\r\nd文e".into());
    let at = |col, row| geometry.area.origin + point(geometry.width * col, geometry.height * row);
    let selected = |ui: &mut VisualTestContext| {
        view.read_with(ui, |view, _| view.screen.term.selection_to_string())
    };
    let plain = Modifiers::default();
    let left = MouseButton::Left;
    ui.simulate_mouse_down(at(0.1, 0.5), left, plain);
    for (x, text) in [(1.8, "a"), (2.2, "a界"), (3.6, "a界b\u{301}"), (1.8, "a")] {
        ui.simulate_mouse_move(at(x, 0.5), left, plain);
        assert_eq!(selected(ui).as_deref(), Some(text));
    }
    ui.simulate_mouse_up(at(0.1, 0.5), left, plain);
    assert_eq!(selected(ui), None);

    let start = at(1.8, 0.5);
    let end = at(2.2, 1.5);
    for (from, to) in [(start, end), (end, start)] {
        ui.simulate_mouse_down(from, left, plain);
        ui.simulate_mouse_up(to, left, plain);
        assert_eq!(selected(ui).as_deref(), Some("界b\u{301}c\nd文"));
    }
}

#[gpui_kit::test]
fn a_wrapped_wide_glyph_is_selected_only_past_its_middle(cx: &mut TestAppContext) {
    let (_, ui, geometry, columns) =
        selection_window(cx, |cols| format!("\x1b[1;{}HA界B", cols - 1));
    let at = |x, y| geometry.area.origin + point(geometry.width * x, geometry.height * y);
    let plain = Modifiers::default();
    let start = at(columns - 1.9, 0.5);
    for (end, text) in [(at(0.1, 1.5), "A"), (at(1.1, 1.5), "A界")] {
        ui.simulate_mouse_down(start, MouseButton::Left, plain);
        ui.simulate_mouse_up(end, MouseButton::Left, plain);
        assert_eq!(copy(ui), text);
    }
}

#[gpui_kit::test]
fn reverse_column_drag_at_either_margin_preserves_the_anchor(cx: &mut TestAppContext) {
    let (view, ui, geometry, columns) = selection_window(cx, |cols| {
        let penultimate = cols - 1;
        format!("X1\x1b[1;{penultimate}H2A\r\nY3\x1b[2;{penultimate}H4B")
    });
    ui.update(|_, cx| cx.global_mut::<Preferences>().clear_after_copy = false);
    let at = |x, y| geometry.area.origin + point(geometry.width * x, geometry.height * y);
    let right = at(columns - 0.1, 0.5);
    let left = at(columns - 0.9, 1.5);
    for (from, to, text, beyond, extended) in [
        (right, left, "A\nB", at(columns - 1.9, 1.5), "2A\n4B"),
        (at(0.1, 1.5), at(0.9, 0.5), "X\nY", at(1.9, 0.5), "X1\nY3"),
    ] {
        ui.simulate_mouse_down(from, MouseButton::Left, Modifiers::alt());
        ui.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        ui.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        assert_eq!(copy(ui), text);
        ui.simulate_click(beyond, Modifiers::shift());
        assert_eq!(copy(ui), extended);
        ui.simulate_click(from, Modifiers::shift());
        assert_eq!(
            view.read_with(ui, |v, _| v.screen.term.selection_to_string()),
            None
        );
    }
}
