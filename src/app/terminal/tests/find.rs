use std::time::Duration;

use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, ScrollDelta, ScrollEvent,
    Styled, TestAppContext, VisualTestContext, Window, base::Root, div, point, px, size,
    test::TestWindowExt,
};
use tokio::sync::mpsc;

use super::{Command, Output, Terminal, input_bytes, terminal_window};
use crate::app::terminal::FindChanged;

struct SearchView(Entity<Terminal>);

impl Render for SearchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = self.0.update(cx, |view, cx| view.find_toolbar(cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(bar)
            .child(div().flex_1().min_h_0().child(self.0.clone()))
    }
}

fn open_query(
    cx: &mut TestAppContext,
) -> (
    Entity<Terminal>,
    mpsc::UnboundedReceiver<Command>,
    mpsc::Sender<Output>,
    &mut VisualTestContext,
) {
    let (input, commands) = mpsc::unbounded_channel();
    let (output, packets) = mpsc::channel(1);
    let (terminal, ui) = terminal_window(cx, input, packets);
    ui.update(|window, cx| {
        let view = cx.new(|cx| {
            cx.subscribe(&terminal, |_, _, _: &FindChanged, cx| cx.notify())
                .detach();
            SearchView(terminal.clone())
        });
        window.replace_root(cx, |window, cx| Root::new(view, window, cx));
        terminal.update(cx, |view, cx| {
            view.screen.feed(b"Err\r\nERR", |_| {});
            window.focus(&view.focus, cx);
        });
        window.render_frame(cx);
    });
    ui.simulate_keystrokes("ctrl-shift-f e r r");
    (terminal, commands, output, ui)
}

fn resize(ui: &mut VisualTestContext, width: f32) {
    ui.simulate_resize(size(px(width), px(350.)));
    ui.update(|window, cx| window.render_frame(cx));
    ui.run_until_parked();
}

fn wheel(terminal: &Entity<Terminal>, ui: &mut VisualTestContext, lines: f32) {
    let geometry = terminal.read_with(ui, |view, _| view.geometry);
    ui.simulate_event(ScrollEvent {
        position: geometry.area.center(),
        delta: ScrollDelta::Pixels(point(px(0.), geometry.height * lines)),
        ..Default::default()
    });
}

#[gpui_kit::test]
fn find_copies_the_current_match_without_leaving_the_query(cx: &mut TestAppContext) {
    let (_, mut commands, _output, ui) = open_query(cx);
    ui.simulate_keystrokes("ctrl-shift-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "ERR");
    ui.simulate_keystrokes("shift-enter");
    resize(ui, 530.);
    ui.simulate_keystrokes("ctrl-shift-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "Err");
    ui.simulate_keystrokes("ctrl-shift-f3 ctrl-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "err");
    ui.simulate_keystrokes("x ctrl-shift-c escape ctrl-f f3");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "err");
    assert_eq!(input_bytes(&mut commands), b"\x06\x1bOR");
}

#[gpui_kit::test]
fn refining_during_live_output_copies_the_new_columns_before_refresh(cx: &mut TestAppContext) {
    let (terminal, _commands, output, ui) = open_query(cx);
    output
        .try_send(Output::Data("\r中文 ERROR".as_bytes().into()))
        .unwrap();
    ui.run_until_parked();
    ui.simulate_keystrokes("o r ctrl-shift-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "ERROR");
    ui.background_executor
        .advance_clock(Duration::from_millis(120));
    ui.run_until_parked();
    assert_eq!(
        terminal
            .read_with(ui, |view, _| view.screen.term.selection_to_string())
            .as_deref(),
        Some("ERROR")
    );
}

#[gpui_kit::test]
fn stepping_after_screen_and_history_clear_updates_the_search_bar(cx: &mut TestAppContext) {
    let (terminal, _commands, output, ui) = open_query(cx);
    output
        .try_send(Output::Data(b"\x1b[2J\x1b[3JOK".as_slice().into()))
        .unwrap();
    ui.run_until_parked();
    let mut changes = ui.events::<FindChanged, _>(&terminal);
    ui.simulate_keystrokes("f3");
    assert!(terminal.read_with(ui, |view, _| view.screen.term.selection.is_none()));
    assert!(changes.try_recv().is_ok());
}

#[gpui_kit::test]
fn scrolling_away_keeps_context_until_the_next_explicit_jump(cx: &mut TestAppContext) {
    let (terminal, _commands, output, ui) = open_query(cx);
    resize(ui, 850.);
    let rows = (1..=80)
        .map(|row| format!("context-{row}"))
        .collect::<Vec<_>>();
    let log = format!(
        "\r\n{}\r\nERROR\r\n{}",
        "prefix ".repeat(350),
        rows.join("\r\n")
    );
    output.try_send(Output::Data(log.into())).unwrap();
    ui.run_until_parked();
    ui.simulate_keystrokes("o r");
    let visible =
        |ui: &mut VisualTestContext| terminal.read_with(ui, |view, _| view.screen.visible_text());
    assert!(visible(ui).contains("ERROR"));
    wheel(&terminal, ui, -12.5);
    let first = visible(ui);
    wheel(&terminal, ui, -0.5);
    let reading = visible(ui);
    assert!(reading.starts_with("context-"));
    assert_eq!(reading.lines().next(), first.lines().nth(1));
    resize(ui, 680.);
    ui.simulate_keystrokes("ctrl-shift-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "ERROR");
    assert_eq!(visible(ui), reading);
    ui.simulate_keystrokes("f3");
    assert!(visible(ui).contains("ERROR"));
    resize(ui, 280.);
    ui.background_executor
        .advance_clock(Duration::from_millis(120));
    ui.run_until_parked();
    assert!(visible(ui).contains("ERROR"));
}

#[gpui_kit::test]
fn a_new_hit_during_reflow_does_not_replace_the_copied_match(cx: &mut TestAppContext) {
    let (terminal, _commands, output, ui) = open_query(cx);
    resize(ui, 850.);
    let log = format!("{}\r\nERROR", "\r\nprevious line".repeat(50));
    output.try_send(Output::Data(log.into())).unwrap();
    ui.run_until_parked();
    ui.simulate_keystrokes("o r");
    wheel(&terminal, ui, 10.);
    resize(ui, 560.);
    output
        .try_send(Output::Data(b"\r\nerror".as_slice().into()))
        .unwrap();
    ui.run_until_parked();
    ui.simulate_keystrokes("ctrl-shift-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "ERROR");
    ui.simulate_keystrokes("f3 ctrl-shift-c");
    assert_eq!(ui.read_from_clipboard().unwrap().text().unwrap(), "error");
}

#[gpui_kit::test]
fn dragging_does_not_flash_the_selected_match_on_every_timer_tick(cx: &mut TestAppContext) {
    let (terminal, _commands, _output, ui) = open_query(cx);
    ui.simulate_keystrokes("shift-enter");
    let selection = |ui: &mut VisualTestContext| {
        terminal.read_with(ui, |view, _| view.screen.term.selection_to_string())
    };
    assert_eq!(selection(ui).as_deref(), Some("Err"));
    for width in [530., 610., 690.] {
        resize(ui, width);
        ui.background_executor
            .advance_clock(Duration::from_millis(70));
        ui.run_until_parked();
        assert_eq!(selection(ui), None);
    }
    ui.background_executor
        .advance_clock(Duration::from_millis(40));
    ui.run_until_parked();
    assert_eq!(selection(ui).as_deref(), Some("Err"));
}
