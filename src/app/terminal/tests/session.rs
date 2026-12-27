use gpui_kit::{App, Entity, VisualTestContext, Window, base::Root};
use tokio::sync::mpsc;

use super::{Output, Terminal};
use crate::app::Workspace;

pub(super) fn root(window: &Window, cx: &App) -> Entity<Workspace> {
    Root::read(window, cx)
        .view()
        .clone()
        .downcast::<Workspace>()
        .unwrap()
}

// The workspace runtime stays parked. Drive the real output reader without
// starting local processes or depending on installed shells.
pub(super) fn deliver(
    terminal: &Entity<Terminal>,
    ui: &mut VisualTestContext,
    events: Vec<Output>,
) {
    let (output, packets) = mpsc::channel(events.len());
    for event in events {
        output.try_send(event).unwrap();
    }
    terminal.update(ui, |term, cx| {
        term._events = Terminal::read_output(packets, cx)
    });
    ui.run_until_parked();
}
