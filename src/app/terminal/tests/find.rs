use std::time::Duration;

use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, TestAppContext,
    VisualTestContext, Window, base::Root, div, px, size, test::TestWindowExt,
};
use tokio::sync::mpsc;

use super::{Command, Output, Terminal, input_bytes, terminal_window};
use crate::app::terminal::FindChanged;

struct SearchView(Entity<Terminal>);

impl Render for SearchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = self.0.update(cx, |view, cx| view.find_toolbar(cx));
        div().children(bar).child(self.0.clone())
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
