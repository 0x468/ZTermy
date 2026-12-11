mod files;
mod form;
mod identity;
mod pane;
mod saved;
mod tab;
mod terminal;

use std::{cell::Cell, process::ExitCode, rc::Rc};

use crate::NAME;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    component::{
        ActiveTheme, IconName, Sizable, Theme,
        button::{Button, ButtonVariants},
        menu::DropdownMenu,
        tab::{Tab, TabBar},
    },
    *,
};
use pane::{Pane, TabChanged};
use saved::SavedConnections;
use tab::{LocalTab, SessionTab};
use terminal::{FindChanged, Shell};
use tokio::runtime::{Builder, Handle};

actions!(
    workspace,
    [
        NewTab,
        ChooseProfile,
        NewPowerShell,
        NewCmd,
        CloseTab,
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
    profile_trigger: FocusHandle,
    find_subscription: Option<(EntityId, Subscription)>,
    tab_scroll: ScrollHandle,
    last_tab_layout: Option<(usize, Pixels)>,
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
            profile_trigger: cx.focus_handle(),
            find_subscription: None,
            tab_scroll: ScrollHandle::new(),
            last_tab_layout: None,
        };
        workspace.add(window, cx);
        workspace
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = cx.new(|cx| Pane::new(self.runtime.clone(), self.saved.clone(), window, cx));
        cx.subscribe(&pane, |_, _, _: &TabChanged, cx| cx.notify())
            .detach();
        self.tabs.push(SessionTab::Ssh(pane));
        self.select(self.tabs.len() - 1, window, cx);
    }

    fn add_local(&mut self, shell: Shell, window: &mut Window, cx: &mut Context<Self>) {
        let tab = cx.new(|cx| LocalTab::new(shell, self.runtime.clone(), cx));
        self.tabs.push(SessionTab::Local(tab));
        self.select(self.tabs.len() - 1, window, cx);
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.active != index
            && let Some(SessionTab::Ssh(previous)) = self.tabs.get(self.active)
        {
            previous.update(cx, |pane, cx| pane.select(false, window, cx));
        }
        self.active = index;
        self.tabs[index].activate(window, cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() == 1 {
            window.remove_window();
            return;
        }
        self.tabs.remove(self.active);
        self.select(self.active.min(self.tabs.len() - 1), window, cx);
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tabs = TabBar::new("sessions")
            .underline()
            .small()
            .track_scroll(&self.tab_scroll)
            .selected_index(self.active)
            .on_click(cx.listener(|this, i: &usize, window, cx| this.select(*i, window, cx)));
        for tab in &self.tabs {
            tabs = tabs.child(Tab::new().label(tab.title(cx)));
        }
        let menu_action = self.focus.clone();
        let trigger = self.profile_trigger.clone();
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
        let layout = (
            self.active,
            if find.is_some() {
                width - find_width
            } else {
                width
            },
        );
        if self.last_tab_layout != Some(layout) {
            self.tab_scroll.scroll_to_item(self.active);
            self.last_tab_layout = Some(layout);
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Workspace")
            .track_focus(&self.focus)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.add(window, cx)))
            .on_action(move |_: &ChooseProfile, window, cx| {
                trigger.dispatch_action(&base::actions::Confirm { secondary: false }, window, cx);
            })
            .on_action(cx.listener(|this, _: &NewPowerShell, window, cx| {
                this.add_local(Shell::PowerShell, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &NewCmd, window, cx| this.add_local(Shell::Cmd, window, cx)),
            )
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| this.close(window, cx)))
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
                    .child(div().flex_1().min_w_0().child(tabs))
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
                                .tooltip("查找终端内容 · Ctrl+Shift+F")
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
                    .child(
                        Button::new("tab-profiles")
                            .ghost()
                            .small()
                            .icon(IconName::ChevronDown)
                            .accessibility_label("选择终端类型")
                            .track_focus(&self.profile_trigger)
                            .on_click(move |event, window, cx| {
                                // The Kit popover opens on mouse-down. Keyboard activation has no mouse-down.
                                if !matches!(event, ClickEvent::Mouse(_)) {
                                    menu_action.dispatch_action(&ChooseProfile, window, cx);
                                }
                            })
                            .tooltip("选择终端类型 · Ctrl+Shift+Space")
                            .dropdown_menu_with_anchor(Anchor::TopRight, |menu, _, _| {
                                menu.accessibility_label("终端类型")
                                    .menu(Shell::PowerShell.name(), Box::new(NewPowerShell))
                                    .menu(Shell::Cmd.name(), Box::new(NewCmd))
                                    .separator()
                                    .menu("SSH 连接", Box::new(NewTab))
                            }),
                    )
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
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-t", NewTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-space", ChooseProfile, Some("Workspace")),
        KeyBinding::new("ctrl-shift-w", CloseTab, Some("Workspace")),
        KeyBinding::new("ctrl-tab", NextTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, Some("Workspace")),
    ]);
}

fn sync_appearance(window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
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
        .with_assets(gpui_kit::assets::Assets)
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
                window.set_window_title(NAME);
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
