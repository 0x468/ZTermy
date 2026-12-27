mod clipboard;
mod directory;
mod find;
mod graphics;
mod history;
mod image_paste;
mod ime;
mod input;
mod local;
mod menu;
mod output;
mod paint;
mod pointer;
pub(super) mod program;
mod prompt;
mod reports;
mod resize;
#[cfg(test)]
mod tests;
mod transport;

use alacritty_terminal::{grid::Scroll, term::TermMode};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::{sync::Arc, time::Instant};
use tokio::sync::mpsc;
use ztermy::ssh::TerminalChannel;
use ztermy::terminal::{GridSize, Screen, path::PathHit};

pub(super) use directory::ShellDirectory;
pub(super) use image_paste::{ImagePasteChanged, PasteProgress};
pub(super) use local::Shell;
pub(super) use paint::{ink, palette};
pub(super) use prompt::DIRECTORY_DEBOUNCE;
pub(super) use transport::mux;
use transport::{Command, Output};

use super::settings::{FontSize, preferences};

struct Remote {
    prompt: prompt::Prompt,
    connection: Arc<ztermy::ssh::Connection>,
    directory: Entity<ShellDirectory>,
    runtime: tokio::runtime::Handle,
}

pub(super) struct Terminal {
    state: State,
    screen: output::SessionScreen,
    graphics: graphics::Graphics,
    input: transport::Input,
    local_shell: Option<Shell>,
    focus: FocusHandle,
    echo_window: Option<winsafe::HWND>,
    pub(super) font_size_override: Option<FontSize>,
    geometry: paint::Geometry,
    size_hint: Option<super::grip::Hint>,
    history_trim: resize::HistoryTrim,
    history: Entity<history::HistoryBar>,
    ime: ime::Composition,
    pointer: pointer::Pointer,
    find: Option<find::FindBar>,
    find_options: find::Options,
    remote: Option<Remote>,
    pub(super) mux: Option<mux::Endpoint>,
    pub(super) mux_window: Option<SharedString>,
    paste_progress: Option<PasteProgress>,
    sync_timer: Option<(Instant, Task<()>)>,
    _focus_events: [Subscription; 3],
    _events: Task<()>,
}

enum State {
    Opening,
    Running,
    Ended,
}

pub(super) enum ShellActivity {
    Submitted,
    Response,
    Prompt,
    Closed,
}
impl EventEmitter<ShellActivity> for Terminal {}

pub(super) struct ShellOpened;
impl EventEmitter<ShellOpened> for Terminal {}

pub(super) struct Exited {
    pub message: String,
    pub opened: bool,
}
impl EventEmitter<Exited> for Terminal {}

#[derive(Clone)]
pub(super) struct FindChanged;
impl EventEmitter<FindChanged> for Terminal {}

pub(super) struct OpenFiles(pub Option<PathHit>);
impl EventEmitter<OpenFiles> for Terminal {}

impl Terminal {
    pub(super) fn local(
        shell: Shell,
        runtime: &tokio::runtime::Handle,
        initial: GridSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (input, output) = local::start(shell, runtime, initial);
        let mut term = Self::new(input, output, initial, window, cx);
        term.local_shell = Some(shell);
        term
    }

    pub(super) fn ssh(
        open: impl Future<Output = anyhow::Result<TerminalChannel>> + Send + 'static,
        host: &str,
        connection: Arc<ztermy::ssh::Connection>,
        runtime: &tokio::runtime::Handle,
        initial: GridSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let channels = transport::start(open, host.to_owned(), runtime);
        Self::connected(channels, connection, runtime, initial, window, cx)
    }

    pub(super) fn multiplexed(
        pane: mux::Port,
        connection: Arc<ztermy::ssh::Connection>,
        runtime: &tokio::runtime::Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut term = Self::connected(pane.channels, connection, runtime, pane.size, window, cx);
        term.mux = Some(pane.endpoint);
        term.mux_window = pane.name.map(Into::into);
        term
    }

    fn connected(
        (input, output): transport::Channels,
        connection: Arc<ztermy::ssh::Connection>,
        runtime: &tokio::runtime::Handle,
        initial: GridSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut term = Self::new(input, output, initial, window, cx);
        term.remote = Some(Remote {
            prompt: prompt::Prompt::default(),
            connection,
            directory: cx.new(|_| ShellDirectory::default()),
            runtime: runtime.clone(),
        });
        term
    }

    pub(super) fn inherit_session(
        &mut self,
        previous: &Entity<Self>,
        same_host: bool,
        cx: &mut Context<Self>,
    ) {
        self.font_size_override = previous.read(cx).font_size_override;
        if same_host
            && preferences(cx).keep_output
            && self.mux.is_none()
            && previous.read(cx).mux.is_none()
        {
            // Move only the grid. A new transport owns its parser, terminal modes and replies.
            previous.update(cx, |old, _| {
                if old.screen.term.mode().contains(TermMode::ALT_SCREEN) {
                    old.screen.term.swap_alt();
                }
                old.screen.term.scroll_display(Scroll::Bottom);
                old.screen.resize(self.screen.size());
                let grid = old.screen.term.grid_mut();
                grid.cursor = Default::default();
                grid.saved_cursor = Default::default();
                grid.clear_viewport();
                std::mem::swap(self.screen.term.grid_mut(), grid);
            });
        }
    }

    pub(super) fn shell_running(&self) -> bool {
        matches!(self.state, State::Running) && !self.input.is_closed()
    }

    pub(super) fn shell_directory(&self) -> &Entity<ShellDirectory> {
        &self.remote.as_ref().unwrap().directory
    }

    fn new(
        input: impl Into<transport::Input>,
        output: mpsc::Receiver<Output>,
        initial: GridSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let events = Self::read_output(output, cx);
        cx.on_release(|terminal, cx| terminal.graphics.drop_tiles(cx))
            .detach();
        let (focus, focus_events) = Self::window_focus(window, cx);
        let terminal = cx.weak_entity();
        Self {
            state: State::Opening,
            screen: output::SessionScreen::new(Screen::new(initial)),
            graphics: Default::default(),
            input: input.into(),
            local_shell: None,
            focus,
            echo_window: None,
            font_size_override: None,
            geometry: paint::Geometry::default(),
            size_hint: None,
            history_trim: Default::default(),
            history: cx.new(|_| history::HistoryBar::new(terminal)),
            ime: ime::Composition::default(),
            pointer: pointer::Pointer::default(),
            find: None,
            find_options: find::Options::default(),
            remote: None,
            mux: None,
            mux_window: None,
            paste_progress: None,
            sync_timer: None,
            _focus_events: focus_events,
            _events: events,
        }
    }

    fn window_focus(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (FocusHandle, [Subscription; 3]) {
        let focus = cx.focus_handle();
        let events = [
            cx.on_focus(&focus, window, |terminal, _, _| terminal.report_focus(true)),
            cx.on_blur(&focus, window, |terminal, _, _| {
                terminal.report_focus(false)
            }),
            // A minimized window may not draw the frame that dispatches blur until it is restored.
            cx.observe_window_activation(window, |terminal, window, _| {
                terminal.report_focus(terminal.has_input_focus(window));
            }),
        ];
        // GPUI can draw a new window before its focus listeners become active.
        cx.defer_in(window, |terminal, window, _| {
            terminal.report_focus(terminal.has_input_focus(window));
        });
        (focus, events)
    }

    pub(super) fn move_to_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The source can close before its next blur or IME cancellation.
        self.report_focus(false);
        (self.focus, self._focus_events) = Self::window_focus(window, cx);
        self.ime = ime::Composition::default();
        self.pointer = pointer::Pointer::default();
        self.graphics.drop_tiles(cx);
        if let Some(find) = &mut self.find {
            find.move_to_window(window, cx);
        }
    }

    fn has_input_focus(&self, window: &Window) -> bool {
        window.is_window_active() && self.focus.is_focused(window)
    }

    fn focus_body(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(find) = &mut self.find
            && find.resume
        {
            find.resume = false;
            cx.emit(FindChanged);
            cx.notify();
        }
        window.focus(&self.focus, cx);
    }

    pub(super) fn owns_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.is_focused(window)
            || self
                .find
                .as_ref()
                .is_some_and(|find| find.has_focus(window, cx))
    }

    fn report_focus(&mut self, focused: bool) {
        if self.screen.term.is_focused == focused {
            return;
        }
        self.screen.term.is_focused = focused;
        if focused && let Some(endpoint) = &self.mux {
            endpoint.focus();
        }
        if !focused {
            self.echo_window = None;
            self.pointer.cancel_selection_drag();
        }
        if self.input_mode().contains(TermMode::FOCUS_IN_OUT) {
            let report = if focused { b"\x1b[I" } else { b"\x1b[O" };
            let _ = self.input.send(Command::Input(report.to_vec()));
        }
    }

    fn has_remote_files(&self) -> bool {
        self.remote
            .as_ref()
            .is_some_and(|remote| !remote.connection.is_closed())
    }

    // A disconnected full-screen program can leave mouse reporting enabled.
    fn input_mode(&self) -> TermMode {
        match self.state {
            State::Ended => TermMode::empty(),
            _ => *self.screen.term.mode(),
        }
    }

    fn font_size(&self, cx: &App) -> FontSize {
        self.font_size_override
            .unwrap_or_else(|| preferences(cx).font_size)
    }

    fn zoom(&mut self, step: i32, cx: &mut Context<Self>) {
        if step == 0 {
            self.font_size_override = None;
        } else {
            let current = self.font_size(cx);
            let next = FontSize::from(current.value() + step);
            if next == current {
                return;
            }
            self.font_size_override = Some(next);
        }
        if !self.ime.active() {
            cx.notify();
        }
    }

    fn reveal_input(&mut self, cx: &mut Context<Self>) {
        self.history.read(cx).discard_request();
        if self.screen.term.grid().display_offset() != 0 {
            self.screen.term.scroll_display(Scroll::Bottom);
            self.pointer.reset_scroll();
            cx.notify();
        }
    }

    fn send(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) -> bool {
        self.send_as(bytes, Command::Input, cx)
    }

    fn send_as<T: AsRef<[u8]>>(
        &mut self,
        bytes: T,
        wrap: fn(T) -> Command,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(self.state, State::Ended) {
            return false;
        }
        if let Some(remote) = &mut self.remote
            && remote
                .prompt
                .input(bytes.as_ref(), *self.screen.term.mode())
        {
            cx.emit(ShellActivity::Submitted);
        }
        self.cancel_image_paste(cx);
        if self.screen.term.selection.take().is_some() {
            cx.notify();
        }
        self.reveal_input(cx);
        let sent = self.input.send(wrap(bytes)).is_ok();
        if sent && self.screen.term.is_focused {
            self.echo_window = winsafe::HWND::GetActiveWindow();
        }
        sent
    }
}

impl Focusable for Terminal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.find
            .as_ref()
            .filter(|find| find.resume)
            .map_or_else(|| self.focus.clone(), |find| find.field.focus_handle(cx))
    }
}

impl Render for Terminal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.schedule_find_refresh(cx);
        let entity = cx.entity();
        let layout = entity.clone();
        let tracking_mouse = self.input_mode().intersects(TermMode::MOUSE_MODE);
        let modifiers = window.modifiers();
        let remote_links = !tracking_mouse && self.has_remote_files();
        let linking = remote_links && modifiers == Modifiers::control();
        let hover_cell = if linking {
            self.path_cell(window.mouse_position())
        } else {
            None
        };
        let link = hover_cell
            .and_then(|p| self.screen.path_at(p))
            .map(|hit| hit.range);
        let surface = div()
            .id("terminal")
            .when(!self.ime.active(), |view| view.key_context("Terminal"))
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .tab_index(0)
            .role(Role::Terminal)
            .aria_label("终端")
            .when(window.is_a11y_active(), |view| {
                view.aria_value(self.screen.visible_text())
            })
            .when(!tracking_mouse || modifiers.shift, |view| {
                view.cursor_text()
            })
            .when(link.is_some(), |view| view.cursor_pointer())
            .when(linking, |view| {
                view.on_mouse_move(cx.listener(move |terminal, event: &MouseMoveEvent, _, cx| {
                    if terminal.path_cell(event.position) != hover_cell {
                        cx.notify();
                    }
                }))
                .on_hover(cx.listener(|_, inside: &bool, _, cx| {
                    if !inside {
                        cx.notify();
                    }
                }))
            })
            .when(tracking_mouse || remote_links, |view| {
                view.on_modifiers_changed(cx.listener(
                    move |_, event: &ModifiersChangedEvent, _, cx| {
                        if (tracking_mouse && event.modifiers.shift != modifiers.shift)
                            || (remote_links
                                && (event.modifiers == Modifiers::control()) != linking)
                        {
                            cx.notify();
                        }
                    },
                ))
            })
            .on_key_down(cx.listener(Self::key_down))
            .when(remote_links, |view| {
                view.on_drop(cx.listener(Self::drop_path))
            })
            .on_any_mouse_down(cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .map(|mut view| {
                view.interactivity()
                    .on_any_mouse_up(cx.listener(Self::mouse_up));
                for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
                    view = view.on_mouse_up_out(button, cx.listener(Self::mouse_up));
                }
                view
            })
            .on_scroll(cx.listener(Self::scroll))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        layout.update(cx, |view, cx| view.layout(bounds, window, cx))
                    },
                    move |bounds, _, window, cx| {
                        Self::listen_for_selection_drag(&entity, window);
                        let view = entity.read(cx);
                        if !matches!(view.state, State::Ended) {
                            let focus = view.focus.clone();
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity.clone()),
                                cx,
                            );
                        }
                        entity.update(cx, |view, cx| view.paint(bounds, link, window, cx));
                    },
                )
                .size_full(),
            );
        div()
            .relative()
            .size_full()
            .child(self.with_menu(surface, cx))
            .child(self.history_bar())
            .children(self.grid_label(window, cx))
    }
}
