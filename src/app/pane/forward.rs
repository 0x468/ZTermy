mod form;
mod view;

use std::{cell::Cell, sync::Arc};

use gpui_kit::{
    component::{
        ActiveTheme,
        dialog::DialogEntrance,
        input::{InputEvent, InputState},
    },
    *,
};
use tokio::runtime::Handle;
use ztermy::ssh::{
    Connection,
    forward::{Forward, Rule, State},
};

use super::{Pane, SessionState};
use crate::app::{OpenForwards, Workspace};
use form::Mode;

struct Entry {
    id: usize,
    rule: Rule,
    handle: Forward,
    state: State,
    _tracker: Task<()>,
}

pub(super) struct Forwards {
    runtime: Handle,
    connection: Option<Arc<Connection>>,
    mode: Mode,
    listen: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    next: usize,
    entries: Vec<Entry>,
    error: Option<SharedString>,
}

struct CountChanged;
impl EventEmitter<CountChanged> for Forwards {}

impl Workspace {
    pub(in crate::app) fn open_forwards(
        &mut self,
        _: &OpenForwards,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.tabs[self.active].current().ssh() else {
            return;
        };
        let Some((title, panel)) = pane.update(cx, |pane, cx| pane.forward_panel(window, cx))
        else {
            return;
        };
        let opening = Cell::new(true);
        self.workspace_dialog(window, cx, move |dialog, window, cx| {
            if opening.replace(false) {
                window.focus(&panel.read(cx).listen.focus_handle(cx), cx);
            }
            let caption = div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_3()
                .child(div().flex_none().child("端口转发"))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_middle()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(title.clone()),
                );
            dialog
                .title(caption)
                .centered()
                .entrance(DialogEntrance::FadeSlide)
                .w(px(540.).min(window.viewport_size().width - px(40.)))
                .child(panel.clone())
        });
    }
}

impl Pane {
    pub(in crate::app) fn can_forward(&self) -> bool {
        self.session.as_ref().is_some_and(|session| {
            matches!(session.state, SessionState::Connected) && session.terminal().is_some()
        })
    }

    fn forward_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(SharedString, Entity<Forwards>)> {
        if !self.can_forward() {
            return None;
        }
        let session = self.session.as_mut().unwrap();
        let panel = session.forwards.get_or_insert_with(|| {
            let panel = cx.new(|cx| {
                Forwards::new(self.runtime.clone(), session.connection.clone(), window, cx)
            });
            cx.subscribe(&panel, |_, _, _: &CountChanged, cx| cx.notify())
                .detach();
            panel
        });
        Some((session.title.clone(), panel.clone()))
    }
}

impl Forwards {
    fn new(
        runtime: Handle,
        connection: Arc<Connection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let listen = cx.new(|cx| InputState::new(window, cx).placeholder("自动"));
        let host = cx.new(|cx| InputState::new(window, cx).default_value("127.0.0.1"));
        let port = cx.new(|cx| InputState::new(window, cx).placeholder("端口"));
        for field in [&listen, &host, &port] {
            cx.subscribe(field, |this, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.start(cx),
                InputEvent::Change if this.error.take().is_some() => cx.notify(),
                _ => {}
            })
            .detach();
        }
        Self {
            runtime,
            connection: Some(connection),
            mode: Mode::Local,
            listen,
            host,
            port,
            next: 0,
            entries: Vec::new(),
            error: None,
        }
    }

    pub(super) fn move_to_window(&self, window: &mut Window, cx: &mut App) {
        for field in [&self.listen, &self.host, &self.port] {
            crate::app::input::rebind_input(field, window, cx);
        }
    }

    pub(super) fn shutdown(&mut self, cx: &mut Context<Self>) {
        self.entries.clear();
        self.connection = None;
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(connection) = &self.connection else {
            return;
        };
        let rule = self.mode.rule(
            &self.listen.read(cx).value(),
            &self.host.read(cx).value(),
            &self.port.read(cx).value(),
        );
        let rule = match rule {
            Ok(rule) => rule,
            Err(message) => {
                self.error = Some(message.into());
                cx.notify();
                return;
            }
        };
        self.error = None;
        let handle = Forward::start(&self.runtime, connection, rule.clone());
        let mut updates = handle.status();
        let id = self.next;
        self.next += 1;
        let tracker = cx.spawn(async move |view, cx| {
            loop {
                let state = updates.borrow_and_update().clone();
                let done = matches!(state, State::Stopped | State::Failed(_));
                if view
                    .update(cx, |panel, cx| panel.changed(id, state, cx))
                    .is_err()
                    || done
                    || updates.changed().await.is_err()
                {
                    break;
                }
            }
        });
        self.entries.insert(
            0,
            Entry {
                id,
                rule,
                handle,
                state: State::Starting,
                _tracker: tracker,
            },
        );
        cx.emit(CountChanged);
        cx.notify();
    }

    fn changed(&mut self, id: usize, state: State, cx: &mut Context<Self>) {
        let Some(index) = self.entries.iter().position(|row| row.id == id) else {
            return;
        };
        match state {
            State::Stopped | State::Failed(_) => {
                self.entries.remove(index);
                if let State::Failed(message) = state {
                    self.error = Some(message.into());
                }
                cx.emit(CountChanged);
            }
            state => self.entries[index].state = state,
        }
        cx.notify();
    }
}
