use std::time::Duration;

use gpui_kit::{
    Focusable, MouseButton, TestAppContext, VisualTestContext, point, px, test::TestWindowExt,
};

use super::{Output, input_bytes, open_query, resize};

#[gpui_kit::test]
fn toggling_find_options_reuses_the_query_and_clicking_out_allows_shell_input(
    cx: &mut TestAppContext,
) {
    let (terminal, mut commands, output, ui) = open_query(cx);
    output
        .try_send(Output::Data(b"\r\nerror".as_slice().into()))
        .unwrap();
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        window.click("find-case", cx);
        window.render_frame(cx);
        assert_eq!(
            terminal
                .read(cx)
                .screen
                .term
                .selection_to_string()
                .as_deref(),
            Some("err")
        );
        window.click("find-word", cx);
        window.render_frame(cx);
        assert_eq!(window.find("find-next").disabled(), Some(true));
        window.click("find-case", cx);
        window.render_frame(cx);
        assert_eq!(
            terminal
                .read(cx)
                .screen
                .term
                .selection_to_string()
                .as_deref(),
            Some("ERR")
        );
    });
    let body = terminal.read_with(ui, |view, _| view.geometry.area.center());
    ui.simulate_click(body, Default::default());
    ui.update(|window, cx| {
        window.render_frame(cx);
        let view = terminal.read(cx);
        assert!(view.focus.is_focused(window));
    });
    ui.simulate_keystrokes("x");
    assert_eq!(input_bytes(&mut commands), b"x");
    output
        .try_send(Output::Data(b"\r\nERR".as_slice().into()))
        .unwrap();
    ui.run_until_parked();
    ui.background_executor
        .advance_clock(Duration::from_millis(120));
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find("find-close").visible());
        let view = terminal.read(cx);
        assert_eq!(view.screen.term.selection_to_string(), None);
        assert_eq!(
            view.find.as_ref().unwrap().field.read(cx).value().as_ref(),
            "err"
        );
    });
}

#[gpui_kit::test]
fn moving_find_keeps_the_controls_reachable_after_resize(cx: &mut TestAppContext) {
    let (terminal, _commands, _output, ui) = open_query(cx);
    resize(ui, 860.);
    let (field, input) = ui.update(|window, cx| {
        window.render_frame(cx);
        let field = terminal.read(cx).find.as_ref().unwrap().field.entity_id();
        (field, window.find(("input", field)).bounds())
    });
    let grip = point(input.left() - px(10.), input.center().y);
    let target = point(px(38.), px(320.));
    ui.simulate_mouse_move(grip, None, Default::default());
    ui.simulate_mouse_down(grip, MouseButton::Left, Default::default());
    ui.simulate_mouse_move(target, MouseButton::Left, Default::default());
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(cx.has_active_drag());
    });
    ui.simulate_keystrokes("escape");
    ui.simulate_mouse_up(target, MouseButton::Left, Default::default());
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(("input", field)).bounds(), input);
        window.drag(grip, target, cx);
        window.render_frame(cx);
        let moved = window.find(("input", field)).bounds().origin;
        assert!(moved.x < px(70.) && moved.y > px(280.), "{moved:?}");
        assert!(
            terminal
                .read(cx)
                .find
                .as_ref()
                .unwrap()
                .field
                .focus_handle(cx)
                .is_focused(window)
        );
    });
    resize(ui, 240.);
    ui.update(|window, cx| {
        window.render_frame(cx);
        let close = window.find("find-close").bounds();
        assert!(
            close.right() <= px(240.) && close.bottom() <= px(350.),
            "{close:?}"
        );
        window.click("find-prev", cx);
    });
    ui.simulate_keystrokes("ctrl-shift-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "Err");
}

#[gpui_kit::test]
fn idle_fade_waits_for_blur_and_is_cancelled_by_hover(cx: &mut TestAppContext) {
    let (terminal, _commands, _output, ui) = open_query(cx);
    resize(ui, 860.);
    let options = ui.update(|window, cx| {
        cx.set_reduce_motion(true);
        window.render_frame(cx);
        let next = window.find("find-next").bounds();
        let close = window.find("find-close").bounds();
        point((next.right() + close.left()) * 0.5, next.center().y)
    });
    ui.simulate_click(options, Default::default());
    ui.update(|window, cx| {
        window.render_frame(cx);
        window.within("popup-menu").click(0usize, cx);
    });
    let alpha = |ui: &mut VisualTestContext, ms: u64| {
        ui.background_executor
            .advance_clock(Duration::from_millis(ms));
        ui.run_until_parked();
        ui.update(|window, cx| {
            window.render_frame(cx);
            let center = |name| {
                window
                    .find(name)
                    .bounds()
                    .center()
                    .scale(window.scale_factor())
            };
            let case = center("find-case");
            let close = center("find-close");
            window
                .painted_quads()
                .into_iter()
                .rev()
                .find(|quad| {
                    !quad.background.is_transparent()
                        && quad.bounds.contains(&case)
                        && quad.bounds.contains(&close)
                })
                .unwrap()
                .background
                .as_solid()
                .unwrap()
                .a
        })
    };
    let body = terminal.read_with(ui, |view, _| view.geometry.area.center());
    ui.simulate_click(body, Default::default());
    assert_eq!(alpha(ui, 2000), 1.);
    ui.update(|window, cx| window.hover("find-prev", cx));
    assert_eq!(alpha(ui, 3200), 1.);
    ui.simulate_click(body, Default::default());
    alpha(ui, 0);
    assert!(alpha(ui, 3200) < 0.5);
    ui.update(|window, cx| window.hover("find-next", cx));
    assert_eq!(alpha(ui, 0), 1.);
}
