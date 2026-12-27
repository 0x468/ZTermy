mod alerts;

use std::time::Duration;

use bytes::Bytes;
use gpui_kit::{
    Entity, EntityId, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, component::WindowExt, point, test::TestWindowExt,
};

use super::{
    Output, Terminal,
    session::{deliver, root},
};
use crate::app::{
    Workspace,
    settings::Preferences,
    splits::Edge,
    terminal::{Shell, reports::Reports},
    tests::workspace,
};

struct Split {
    work: Entity<Workspace>,
    id: [EntityId; 2],
    term: [Entity<Terminal>; 2],
    front: Entity<Terminal>,
}

impl Split {
    fn tab(&self, index: usize, ui: &mut VisualTestContext) -> Point<Pixels> {
        ui.update(|_, cx| {
            let scroll = &self.work.read(cx).tab_scroll;
            scroll.bounds_for_item(index).unwrap().center() + scroll.offset()
        })
    }
}

fn background(ui: &mut VisualTestContext) -> Split {
    ui.update(|window, _| window.activate_window());
    ui.run_until_parked();
    let split = ui.update(|window, cx| {
        cx.global_mut::<Preferences>().close_on_exit = false;
        let work = root(window, cx);
        let (id, term, front) = work.update(cx, |view, cx| {
            view.add_local(Shell::Cmd, window, cx);
            view.close(0, window, cx);
            view.split_current(Edge::Right, window, cx);
            let panes = &view.tabs[0].sessions;
            let id = [0, 1].map(|i| panes[i].id());
            let term = [0, 1].map(|i| panes[i].terminal_view(cx).unwrap());
            view.add_local(Shell::Cmd, window, cx);
            (id, term, view.tabs[1].current().terminal_view(cx).unwrap())
        });
        Split {
            work,
            id,
            term,
            front,
        }
    });
    for terminal in &split.term {
        deliver(terminal, ui, vec![Output::Opened]);
    }
    ui.update(|window, cx| window.render_frame(cx));
    split
}

fn tick(ui: &mut VisualTestContext, ms: u64) {
    ui.background_executor
        .advance_clock(Duration::from_millis(ms));
    ui.run_until_parked();
    ui.update(|window, cx| window.render_frame(cx));
}

#[gpui_kit::test]
fn hover_does_not_activate_and_crossing_the_gap_can_reach_the_other_pane(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let split = background(ui);
    let tab = split.tab(0, ui);
    ui.simulate_mouse_move(tab, None, Default::default());
    tick(ui, 200);
    ui.update(|window, _| assert!(window.try_find("pane-peek").is_none()));
    tick(ui, 180);
    let row = ui.update(|window, cx| {
        assert!(split.front.read(cx).owns_focus(window, cx));
        window.find(("pane-choice", split.id[0])).bounds().center()
    });
    ui.simulate_mouse_move(row, None, Default::default());
    tick(ui, 220);
    ui.simulate_click(row, Default::default());
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("pane-peek").is_none());
        assert!(split.term[0].read(cx).owns_focus(window, cx));
        assert_eq!(split.work.read(cx).active, 0);
    });
}

#[gpui_kit::test]
fn adjacent_hover_updates_immediately_and_escape_still_reaches_the_shell(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let split = background(ui);
    let mut reports = Reports::default();
    deliver(
        &split.front,
        ui,
        vec![
            Output::Opened,
            reports.packet("", Bytes::from_static(b"\x1b]7501;state=working\x07")),
        ],
    );
    let (send, mut received) = tokio::sync::mpsc::unbounded_channel();
    split.front.update(ui, |term, _| term.input = send.into());

    let left = split.tab(0, ui);
    let right = split.tab(1, ui);
    ui.simulate_mouse_move(left, None, Default::default());
    tick(ui, 340);
    ui.update(|window, _| assert!(window.try_find(("pane-choice", split.id[0])).is_some()));
    ui.simulate_mouse_move(right, None, Default::default());
    tick(ui, 20);
    ui.update(|window, cx| {
        let id = split.work.read(cx).tabs[1].current().id();
        assert!(window.try_find(("pane-choice", id)).is_some());
        assert!(window.try_find(("pane-choice", split.id[0])).is_none());
    });
    ui.simulate_keystrokes("escape");
    tick(ui, 20);
    assert_eq!(super::input_bytes(&mut received), b"\x1b");
    ui.update(|window, _| assert!(window.try_find("pane-peek").is_none()));

    deliver(
        &split.front,
        ui,
        vec![reports.packet("", Bytes::from_static(b"\x1b]7501;state=clear\x07"))],
    );
    ui.simulate_mouse_move(left, None, Default::default());
    ui.simulate_mouse_move(right, None, Default::default());
    tick(ui, 400);
    ui.update(|window, _| assert!(window.try_find("pane-peek").is_none()));
}

#[gpui_kit::test]
fn picker_can_target_a_hidden_sibling_by_directory_and_escape_keeps_the_original_focus(
    cx: &mut TestAppContext,
) {
    let (_runtime, ui) = workspace(cx);
    let split = background(ui);
    let output =
        Reports::default().packet("", Bytes::from_static(b"\x1b]7;file:///var/log/nginx\x07"));
    deliver(&split.term[0], ui, vec![output]);
    ui.update(|window, cx| {
        window.render_frame(cx);
        window.click(("pane-picker", split.id[1]), cx);
        window.render_frame(cx);
        assert!(window.try_find("pane-peek").is_some());
    });
    ui.simulate_keystrokes("escape");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("pane-peek").is_none());
        assert!(split.front.read(cx).owns_focus(window, cx));
        split.work.update(cx, |view, cx| {
            view.select(0, window, cx);
            view.toggle_pane_zoom(split.id[1], window, cx);
            view.select(1, window, cx);
        });
    });
    ui.simulate_keystrokes("ctrl-shift-p");
    tick(ui, 100);
    ui.simulate_input("nginx");
    tick(ui, 100);
    ui.simulate_keystrokes("enter");
    tick(ui, 300);
    ui.update(|window, cx| {
        assert!(!window.has_active_dialog(cx));
        assert!(split.term[0].read(cx).owns_focus(window, cx));
    });
}

#[gpui_kit::test]
fn wheel_and_clicking_the_same_trigger_close_without_switching(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let split = background(ui);
    let tab = split.tab(0, ui);
    ui.simulate_mouse_move(tab, None, Default::default());
    tick(ui, 340);
    ui.update(|window, _| assert!(window.try_find("pane-peek").is_some()));
    ui.simulate_event(ScrollEvent {
        position: tab,
        delta: ScrollDelta::Lines(point(0., -1.)),
        ..Default::default()
    });
    tick(ui, 400);
    let trigger = ui.update(|window, _| {
        assert!(
            window.try_find("pane-peek").is_none(),
            "wheel left the preview open"
        );
        window.find(("pane-picker", split.id[1])).bounds().center()
    });
    ui.simulate_click(trigger, Default::default());
    tick(ui, 40);
    ui.update(|window, _| assert!(window.try_find("pane-peek").is_some()));
    ui.simulate_click(trigger, Default::default());
    tick(ui, 400);
    ui.update(|window, cx| {
        assert!(
            window.try_find("pane-peek").is_none(),
            "second click reopened the preview"
        );
        assert!(split.front.read(cx).owns_focus(window, cx));
    });
}

#[gpui_kit::test]
fn opening_a_drag_preview_does_not_mark_the_destination_as_read(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let split = background(ui);
    let from = split.tab(1, ui);
    let to = split.tab(0, ui);
    let left = MouseButton::Left;
    ui.simulate_mouse_move(from, None, Default::default());
    ui.simulate_mouse_down(from, left, Default::default());
    ui.simulate_mouse_move(to, Some(left), Default::default());
    tick(ui, 20);
    ui.simulate_mouse_move(to, Some(left), Default::default());
    tick(ui, 440);
    let mut reports = Reports::default();
    deliver(
        &split.term[1],
        ui,
        vec![reports.packet("", Bytes::from_static(b"\x1b]7501;state=done\x07"))],
    );
    ui.update(|window, cx| {
        let view = split.work.read(cx);
        assert!(cx.has_active_drag());
        assert!(window.try_find("pane-peek").is_none());
        assert_eq!(view.displayed_index(), 0);
        assert!(view.tabs[0].unread());
        assert!(split.front.read(cx).owns_focus(window, cx));
    });
    ui.simulate_keystrokes("escape");
    ui.simulate_mouse_up(to, left, Default::default());
    tick(ui, 20);
    ui.update(|window, cx| {
        split.work.update(cx, |view, cx| {
            assert_eq!(view.displayed_index(), 1);
            assert!(view.tabs[0].unread());
            view.focus_pane(split.id[1], window, cx);
            assert!(!view.tabs[0].unread());
        });
    });
}
