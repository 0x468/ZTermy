mod files;
mod form;
mod identity;
mod landing;
mod pane;
mod profile_menu;
mod row_list;
mod saved;
mod tab;
mod tab_names;
mod tab_switcher;
mod terminal;

use std::{cell::Cell, process::ExitCode, rc::Rc};

use crate::NAME;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    component::{
        ActiveTheme, ElementExt, IconName, Sizable, Theme,
        button::{Button, ButtonVariants},
    },
    *,
};
use pane::{Pane, TabChanged};
use profile_menu::ProfileMenu;
use saved::SavedConnections;
use tab::{SessionTab, TabContent};
use tab_names::EditingName;
use terminal::{FindChanged, Shell};
use tokio::runtime::{Builder, Handle};

actions!(
    workspace,
    [
        NewTab,
        ChooseProfile,
        FilterConnections,
        DuplicateTab,
        NewPowerShell,
        NewCmd,
        CloseTab,
        RenameTab,
        SwitchTab,
        NextTab,
        PreviousTab
    ]
);

struct Workspace {
    tabs: Vec<SessionTab>,
    active: usize,
    runtime: Handle,
    saved: Entity<SavedConnections>,
    focus: FocusHandle,
    profile_menu: ProfileMenu,
    find_subscription: Option<(EntityId, Subscription)>,
    tab_scroll: ScrollHandle,
    tab_width: Pixels,
    editing_name: Option<EditingName>,
}

impl Workspace {
    fn new(
        runtime: Handle,
        directory: anyhow::Result<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = cx.new(|_| SavedConnections::new(directory));
        let mut workspace = Self {
            tabs: vec![],
            active: 0,
            runtime,
            saved,
            focus: cx.focus_handle(),
            profile_menu: ProfileMenu::new(cx),
            find_subscription: None,
            tab_scroll: ScrollHandle::new(),
            tab_width: px(210.),
            editing_name: None,
        };
        workspace.add(window, cx);
        workspace
    }

    fn new_pane(&self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Pane> {
        let pane = cx.new(|cx| Pane::new(self.runtime.clone(), self.saved.clone(), window, cx));
        cx.subscribe_in(&pane, window, |this, pane, _: &TabChanged, window, cx| {
            if pane.read(cx).active {
                this.set_session_title(window, cx);
            }
            cx.notify();
        })
        .detach();
        pane
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_tab_name(window, cx);
        if self.active != index
            && let TabContent::Ssh(previous) = &self.tabs[self.active].content
        {
            previous.update(cx, |pane, cx| pane.select(false, window, cx));
        }
        self.active = index;
        self.tabs[index].activate(window, cx);
        self.set_session_title(window, cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() == 1 {
            window.remove_window();
            return;
        }
        self.commit_tab_name(window, cx);
        let closed = self.tabs.remove(self.active);
        self.active = closed
            .opener
            .and_then(|id| self.tabs.iter().position(|t| t.view().entity_id() == id))
            .unwrap_or_else(|| self.active.min(self.tabs.len() - 1));
        self.select(self.active, window, cx);
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let terminal = self.tabs[self.active].visible_terminal(window, cx);
        if self.find_subscription.as_ref().map(|(id, _)| *id)
            != terminal.as_ref().map(Entity::entity_id)
        {
            self.find_subscription = terminal.as_ref().map(|terminal| {
                let subscription = cx.subscribe(terminal, |_, _, _: &FindChanged, cx| cx.notify());
                (terminal.entity_id(), subscription)
            });
        }
        let find = terminal
            .as_ref()
            .and_then(|terminal| terminal.update(cx, |view, cx| view.find_toolbar(cx)));
        let width = window.viewport_size().width;
        let find_width = (width * 0.48).min(px(410.));
        let tabs = self.tab_strip(cx);
        let measured = self.tab_width;
        let owner = cx.entity();
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Workspace")
            .track_focus(&self.focus)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.add(window, cx)))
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
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &RenameTab, window, cx| {
                this.edit_tab_name(this.active, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SwitchTab, window, cx| this.switch_tabs(window, cx)))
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(42.))
                    .gap_1()
                    .px_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .when(self.tabs.len() > 1, |bar| {
                        bar.child(Self::switch_button(cx))
                    })
                    .child(div().flex_1().min_w_0().child(tabs).on_prepaint(
                        move |bounds, _, cx| {
                            if measured != bounds.size.width {
                                owner.update(cx, |this, cx| {
                                    this.tab_width = bounds.size.width;
                                    this.tab_scroll.scroll_to_item(this.active);
                                    cx.notify();
                                });
                            }
                        },
                    ))
                    .when_some(terminal, |bar, terminal| {
                        if let Some(find) = find {
                            return bar.child(div().w(find_width).flex_shrink_0().child(find));
                        }
                        bar.child(
                            Button::new("find-terminal")
                                .ghost()
                                .small()
                                .icon(IconName::Search)
                                .accessibility_label("查找终端内容")
                                .tooltip("查找终端内容 · Ctrl+Shift+F / Ctrl+Shift+F3")
                                .on_click(move |_, window, cx| {
                                    terminal.update(cx, |view, cx| view.open_find(window, cx))
                                }),
                        )
                    })
                    .child(
                        Button::new("new-tab")
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .accessibility_label("新建标签页")
                            .tooltip("新建 SSH 连接 · Ctrl+Shift+T")
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                    )
                    .child(self.profile_menu.render(&self.focus))
                    .child(
                        Button::new("close-tab")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .accessibility_label("关闭标签页")
                            .tooltip("关闭标签页 · Ctrl+Shift+W")
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.tabs[self.active].view()),
            )
    }
}

fn bind_keys(cx: &mut App) {
    ProfileMenu::bind_keys(cx);
    files::Files::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-t", NewTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-d", DuplicateTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-space", ChooseProfile, Some("Workspace")),
        KeyBinding::new("ctrl-f", FilterConnections, Some("ConnectionLanding")),
        KeyBinding::new("ctrl-shift-w", CloseTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-r", RenameTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-p", SwitchTab, Some("Workspace")),
        KeyBinding::new("ctrl-tab", NextTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, Some("Workspace")),
    ]);
}

fn sync_appearance(window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
}

gpui_kit::assets::icon_assets!(ConnectionIcons, [LockKeyhole, KeyRound, Pencil]);

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(bytes) = ConnectionIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ConnectionIcons.list(path)?);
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
            gpui_kit::init(cx);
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
                sync_appearance(window, cx);
                window.observe_window_appearance(sync_appearance).detach();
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
