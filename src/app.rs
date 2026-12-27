mod about;
mod activity;
mod assets;
mod desktop;
mod dialog;
mod edge_scroll;
mod files;
mod form;
mod frame;
mod grip;
mod handoff;
mod history;
mod identity;
mod input;
mod landing;
mod mux_manager;
mod pane;
mod pane_map;
mod peek;
mod preferences;
mod profile_menu;
mod row_list;
mod saved;
mod settings;
mod splits;
mod startup;
mod tab;
mod tab_names;
mod tab_order;
mod tab_strip;
mod tab_switcher;
mod terminal;
mod theme;
mod workbench;
mod workspace_layout;

use std::{cell::Cell, process::ExitCode, rc::Rc};

use crate::NAME;
use gpui_kit::{prelude::FluentBuilder, *};
use pane::Pane;
use profile_menu::ProfileMenu;
use saved::SavedConnections;
use tab::SessionTab;
use tab_names::EditingName;
use terminal::{FindChanged, Shell};
use tokio::runtime::{Builder, Handle};
use workbench::TaskTab;
use workspace_layout::PanelLayout;

actions!(
    workspace,
    [
        OpenMenu,
        OpenSettings,
        OpenForwards,
        OpenMux,
        NewTab,
        NewSftp,
        ChooseProfile,
        FilterConnections,
        DuplicateTab,
        NewPowerShell,
        NewCmd,
        NewWsl,
        CloseTab,
        RenameTab,
        SwitchTab,
        QuickConnect,
        TogglePanels,
        TogglePaneZoom,
        SeparatePane,
        DetachTab,
        MoveTabLeft,
        MoveTabRight,
        NextTab,
        PreviousTab
    ]
);

#[derive(Clone)]
struct Shared {
    runtime: Handle,
    saved: Entity<SavedConnections>,
    defaults: Rc<Cell<PanelLayout>>,
    transfers: Entity<files::TransferCenter>,
}

struct Workspace {
    shared: Shared,
    tabs: Vec<TaskTab>,
    active: usize,
    focus: FocusHandle,
    profile_menu: ProfileMenu,
    window_menu: Option<frame::WindowMenu>,
    window_pinned: bool,
    hosts: Entity<saved::Hosts>,
    outgoing: Option<WeakEntity<tab_order::Preview>>,
    preview_tab: Option<EntityId>,
    native: Option<isize>,
    dock: workspace_layout::DockState,
    layout_trigger: FocusHandle,
    waiting_for_find: Option<(EntityId, Subscription)>,
    tab_scroll: ScrollHandle,
    title_pending: bool,
    tab_sizing: tab_strip::TabSizing,
    hold_tab_slots: bool,
    hovered_tab: Option<usize>,
    peek: peek::Peek,
    editing_name: Option<EditingName>,
    surface: Bounds<Pixels>,
}

impl Workspace {
    fn new(
        runtime: Handle,
        directory: anyhow::Result<std::path::PathBuf>,
        defaults: PanelLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = Shared {
            runtime,
            saved: cx.new(|_| SavedConnections::new(directory)),
            transfers: cx.new(files::TransferCenter::new),
            defaults: Rc::new(Cell::new(defaults)),
        };
        let mut workspace = Self::shell(shared, window, cx);
        workspace.start_tabs(window, cx);
        workspace
    }

    fn shell(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hosts = cx.new(|cx| saved::Hosts::new(shared.saved.clone(), window, cx));
        cx.subscribe_in(
            &hosts,
            window,
            |this, _, open: &saved::OpenHost, window, cx| {
                this.open_host(open, window, cx);
            },
        )
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.read_current(window, cx);
            } else {
                this.dismiss_peek(cx);
            }
        })
        .detach();
        Self::watch_window_close(window, cx);
        history::track(window, cx);
        Self {
            tabs: vec![],
            active: 0,
            shared,
            hosts,
            native: handoff::native_id(window),
            outgoing: None,
            preview_tab: None,
            dock: workspace_layout::DockState::new(window, cx),
            focus: cx.focus_handle(),
            profile_menu: ProfileMenu::new(cx),
            window_menu: None,
            window_pinned: false,
            layout_trigger: cx.focus_handle(),
            waiting_for_find: None,
            tab_scroll: ScrollHandle::new(),
            title_pending: false,
            tab_sizing: tab_strip::TabSizing::new(window.viewport_size().width),
            hold_tab_slots: false,
            hovered_tab: None,
            peek: Default::default(),
            editing_name: None,
            surface: Bounds::default(),
        }
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_active_drag(window);
        self.dismiss_peek(cx);
        self.commit_tab_name(window, cx);
        if self.active != index {
            self.tabs[self.active].current().deactivate(window, cx);
        }
        self.active = index;
        self.tabs[index].sync_panel(window, cx);
        self.tabs[index].current().activate(window, cx);
        self.read_current(window, cx);
        self.reveal_active_tab(window, cx);
        cx.notify();
    }

    fn target_tab(&self) -> usize {
        self.editing_name
            .as_ref()
            .map_or(self.active, |edit| edit.index)
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_compact(window, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Workspace")
            .track_focus(&self.focus)
            .when(self.peek.active(), |root| {
                root.capture_key_down(cx.listener(Self::peek_key))
            })
            .child(tab_order::cancel_on_right_press())
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release_outside))
            .on_drag_move(cx.listener(Self::drag_across))
            .on_action(cx.listener(Self::open_menu))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::open_forwards))
            .on_action(
                cx.listener(|this, _: &OpenMux, window, cx| this.open_mux_manager(window, cx)),
            )
            .on_action(cx.listener(|this, _: &DetachTab, window, cx| {
                this.detach_tab(this.target_tab(), window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &NewWsl, window, cx| this.add_local(Shell::Wsl, window, cx)),
            )
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.add(window, cx)))
            .on_action(cx.listener(|this, _: &NewSftp, window, cx| this.add_sftp(window, cx)))
            .on_action(cx.listener(|this, _: &DuplicateTab, window, cx| {
                this.duplicate(this.active, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ChooseProfile, window, cx| {
                this.prepare_overlay(window, cx);
                this.profile_menu.open(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewPowerShell, window, cx| {
                this.add_local(Shell::Pwsh, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &NewCmd, window, cx| this.add_local(Shell::Cmd, window, cx)),
            )
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                let index = this.target_tab();
                if this.editing_name.is_none() && this.tabs[index].sessions.len() > 1 {
                    this.close_pane(this.tabs[index].current().id(), window, cx);
                } else {
                    this.close(index, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &TogglePanels, window, cx| this.toggle_panels(window, cx)),
            )
            .on_action(cx.listener(|this, _: &TogglePaneZoom, window, cx| {
                let task = &this.tabs[this.active];
                if task.sessions.len() > 1 {
                    this.toggle_pane_zoom(task.current().id(), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SeparatePane, window, cx| {
                this.separate_current(window, cx);
            }))
            .on_action(
                cx.listener(|this, split: &workbench::SplitPane, window, cx| {
                    this.split_current(split.0, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &RenameTab, window, cx| {
                this.edit_tab_name(this.active, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SwitchTab, window, cx| this.switch_tabs(window, cx)))
            .on_action(
                cx.listener(|this, _: &QuickConnect, window, cx| this.quick_connect(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &MoveTabLeft, _, cx| {
                    this.shift_tab(this.target_tab(), -1, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &MoveTabRight, _, cx| {
                    this.shift_tab(this.target_tab(), 1, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                this.select((this.active + 1) % this.tabs.len(), window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                this.select(
                    (this.active + this.tabs.len() - 1) % this.tabs.len(),
                    window,
                    cx,
                )
            }))
            .child(self.title_bar(window, cx))
            .child(self.toolbar(cx))
            .child(div().flex_1().min_h_0().child(self.workbench(window, cx)))
            .children(self.detach_preview(window, cx))
            .children(self.pane_peek(window, cx))
    }
}

fn bind_keys(cx: &mut App) {
    Workspace::bind_pane_keys(cx);
    ProfileMenu::bind_keys(cx);
    files::Files::bind_keys(cx);
    terminal::Terminal::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("shift-delete", component::input::Cut, Some("Input")).without_repeat(),
        KeyBinding::new("ctrl-insert", component::input::Copy, Some("Input")),
        KeyBinding::new("shift-insert", component::input::Paste, Some("Input")).without_repeat(),
        KeyBinding::new("ctrl-shift-v", component::input::Paste, Some("Input")).without_repeat(),
        KeyBinding::new("ctrl-shift-z", component::input::Redo, Some("Input")),
        KeyBinding::new("ctrl-alt-shift-n", DetachTab, Some("Workspace")).without_repeat(),
        KeyBinding::new("ctrl-shift-u", OpenMux, Some("Terminal")).without_repeat(),
        KeyBinding::new("ctrl-shift-m", OpenMenu, Some("Workspace")),
        KeyBinding::new("ctrl-,", OpenSettings, Some("Workspace")),
        KeyBinding::new("ctrl-shift-t", NewTab, Some("Workspace")).without_repeat(),
        KeyBinding::new("ctrl-shift-s", NewSftp, Some("Workspace")).without_repeat(),
        KeyBinding::new("ctrl-shift-d", DuplicateTab, Some("Workspace")).without_repeat(),
        KeyBinding::new("ctrl-shift-space", ChooseProfile, Some("Workspace")),
        KeyBinding::new("ctrl-f", FilterConnections, Some("ConnectionLanding")),
        KeyBinding::new("ctrl-shift-w", CloseTab, Some("Workspace")).without_repeat(),
        KeyBinding::new("ctrl-shift-r", RenameTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-p", SwitchTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-h", QuickConnect, Some("Workspace")),
        KeyBinding::new("ctrl-shift-p", SwitchTab, Some("SessionPicker")),
        KeyBinding::new("ctrl-shift-h", QuickConnect, Some("SessionPicker")),
        KeyBinding::new("ctrl-shift-b", TogglePanels, Some("Workspace")).without_repeat(),
        KeyBinding::new("ctrl-alt-shift-t", SeparatePane, Some("Workspace")).without_repeat(),
        KeyBinding::new("ctrl-alt-shift-left", MoveTabLeft, Some("Workspace")),
        KeyBinding::new("ctrl-alt-shift-right", MoveTabRight, Some("Workspace")),
        KeyBinding::new("ctrl-tab", NextTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, Some("Workspace")),
    ]);
}

pub fn run() -> ExitCode {
    let runtime = match Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("Could not start session runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    let handle = runtime.handle().clone();
    let status = Rc::new(Cell::new(ExitCode::SUCCESS));
    let window_status = Rc::clone(&status);
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            let loading = cx
                .background_executor()
                .spawn(async { startup::Launch::load() });
            theme::init(cx);
            bind_keys(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.spawn(async move |cx| {
                let launch = loading.await;
                let opening = cx.update(|cx| {
                    let options = launch.options(cx);
                    gpui_kit::open_window(options, cx, move |window, cx| {
                        launch.open(handle, window, cx)
                    })
                });
                if let Err(error) = opening.await {
                    eprintln!("Could not open {NAME}: {error:#}");
                    window_status.set(ExitCode::FAILURE);
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    status.get()
}

#[cfg(test)]
mod tests;
