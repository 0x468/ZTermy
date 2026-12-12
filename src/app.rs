mod files;
mod form;
mod grip;
mod identity;
mod landing;
mod pane;
mod profile_menu;
mod row_list;
mod saved;
mod splits;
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
use gpui_kit::{component::ActiveTheme, *};
use pane::{Pane, Purpose, TabChanged};
use profile_menu::ProfileMenu;
use saved::SavedConnections;
use tab::{SessionTab, TabContent};
use tab_names::EditingName;
use terminal::{FindChanged, Shell};
use tokio::runtime::{Builder, Handle};
use workbench::TaskTab;
use workspace_layout::PanelLayout;

actions!(
    workspace,
    [
        NewTab,
        NewSftp,
        ChooseProfile,
        FilterConnections,
        DuplicateTab,
        NewPowerShell,
        NewCmd,
        CloseTab,
        RenameTab,
        SwitchTab,
        TogglePanels,
        SeparatePane,
        MoveTabLeft,
        MoveTabRight,
        NextTab,
        PreviousTab
    ]
);

struct Workspace {
    tabs: Vec<TaskTab>,
    active: usize,
    runtime: Handle,
    saved: Entity<SavedConnections>,
    focus: FocusHandle,
    profile_menu: ProfileMenu,
    hosts: Entity<saved::Hosts>,
    transfers: Entity<files::TransferCenter>,
    dock: workspace_layout::DockState,
    layout_trigger: FocusHandle,
    find_subscription: Option<(EntityId, Subscription)>,
    tab_scroll: ScrollHandle,
    strip_width: Pixels,
    held_tab_width: Option<Pixels>,
    hovered_tab: Option<usize>,
    editing_name: Option<EditingName>,
    defaults: PanelLayout,
    surface: Bounds<Pixels>,
}

impl Workspace {
    fn new(
        runtime: Handle,
        directory: anyhow::Result<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = cx.new(|_| SavedConnections::new(directory));
        let hosts = cx.new(|cx| saved::Hosts::new(saved.clone(), window, cx));
        cx.subscribe_in(
            &hosts,
            window,
            |this, _, open: &saved::OpenHost, window, cx| {
                this.open_host(open, window, cx);
            },
        )
        .detach();
        let mut workspace = Self {
            tabs: vec![],
            active: 0,
            runtime,
            saved,
            hosts,
            transfers: cx.new(|_| files::TransferCenter::new()),
            dock: workspace_layout::DockState::new(cx),
            focus: cx.focus_handle(),
            profile_menu: ProfileMenu::new(cx),
            layout_trigger: cx.focus_handle(),
            find_subscription: None,
            tab_scroll: ScrollHandle::new(),
            strip_width: window.viewport_size().width,
            held_tab_width: None,
            hovered_tab: None,
            editing_name: None,
            defaults: PanelLayout::default(),
            surface: Bounds::default(),
        };
        workspace.add(window, cx);
        workspace.load_defaults(window, cx);
        Self::watch_window_close(window, cx);
        workspace
    }

    fn new_pane(
        &self,
        purpose: Purpose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Pane> {
        let pane = cx.new(|cx| {
            Pane::new(
                purpose,
                self.runtime.clone(),
                self.saved.clone(),
                self.transfers.clone(),
                window,
                cx,
            )
        });
        cx.observe(&pane, |_, pane, cx| {
            if pane.read(cx).active {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&pane, window, |this, pane, _: &TabChanged, window, cx| {
            this.pane_changed(pane, cx);
            if pane.read(cx).active {
                this.set_session_title(window);
            }
            cx.notify();
        })
        .detach();
        if purpose == Purpose::Terminal {
            cx.subscribe_in(
                &pane,
                window,
                |this, source, path: &files::OpenSftp, window, cx| {
                    this.open_sftp(source, path.0.clone(), window, cx);
                },
            )
            .detach();
        }
        pane
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_active_drag(window);
        self.commit_tab_name(window, cx);
        if self.active != index {
            self.tabs[self.active].current().deactivate(window, cx);
        }
        self.active = index;
        self.tabs[index].current().activate(window, cx);
        self.set_session_title(window);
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
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Workspace")
            .track_focus(&self.focus)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.add(window, cx)))
            .on_action(cx.listener(|this, _: &NewSftp, window, cx| this.add_sftp(window, cx)))
            .on_action(cx.listener(|this, _: &DuplicateTab, window, cx| {
                this.duplicate(this.active, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ChooseProfile, window, cx| {
                this.profile_menu.open(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewPowerShell, window, cx| {
                this.add_local(Shell::PowerShell, window, cx)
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
            .on_action(cx.listener(|this, _: &SeparatePane, window, cx| {
                this.separate_current(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RenameTab, window, cx| {
                this.edit_tab_name(this.active, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SwitchTab, window, cx| this.switch_tabs(window, cx)))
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
            .child(self.toolbar(window, cx))
            .child(div().flex_1().min_h_0().child(self.workbench(window, cx)))
    }
}

fn bind_keys(cx: &mut App) {
    ProfileMenu::bind_keys(cx);
    files::Files::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-t", NewTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-s", NewSftp, Some("Workspace")),
        KeyBinding::new("ctrl-shift-d", DuplicateTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-space", ChooseProfile, Some("Workspace")),
        KeyBinding::new("ctrl-f", FilterConnections, Some("ConnectionLanding")),
        KeyBinding::new("ctrl-shift-w", CloseTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-r", RenameTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-p", SwitchTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-b", TogglePanels, Some("Workspace")),
        KeyBinding::new("ctrl-alt-shift-t", SeparatePane, Some("Workspace")),
        KeyBinding::new("ctrl-alt-shift-left", MoveTabLeft, Some("Workspace")),
        KeyBinding::new("ctrl-alt-shift-right", MoveTabRight, Some("Workspace")),
        KeyBinding::new("ctrl-tab", NextTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, Some("Workspace")),
    ]);
}

gpui_kit::assets::icon_assets!(
    AppIcons,
    [
        LockKeyhole,
        KeyRound,
        UserRound,
        Pencil,
        Terminal,
        Server,
        ServerPlus,
        FolderPlus,
        ArrowUpDown,
        PanelLeft
    ]
);

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(bytes) = AppIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(AppIcons.list(path)?);
        paths.sort_unstable();
        Ok(paths)
    }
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
        .with_assets(AppAssets)
        .run(move |cx| {
            theme::init(cx);
            bind_keys(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let options = WindowOptions {
                show: false,
                window_bounds: Some(WindowBounds::centered(None, size(px(940.), px(640.)), cx)),
                window_min_size: Some(size(px(455.), px(420.))),
                ..Default::default()
            };
            let opening = gpui_kit::open_window(options, cx, move |window, cx| {
                theme::sync_appearance(window, cx);
                window
                    .observe_window_appearance(theme::sync_appearance)
                    .detach();
                window.activate_window();
                cx.new(|cx| Workspace::new(handle, saved::data_directory(), window, cx))
            });
            cx.spawn(async move |cx| {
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
