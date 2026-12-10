mod files;
mod form;
mod identity;
mod pane;
mod terminal;

use std::{cell::Cell, process::ExitCode, rc::Rc};

use crate::NAME;
use gpui_kit::{
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        tab::{Tab, TabBar},
    },
    *,
};
use pane::{Pane, Renamed};
use tokio::runtime::{Builder, Handle};

actions!(workspace, [NewTab, CloseTab, NextTab, PreviousTab]);

struct Workspace {
    tabs: Vec<Entity<Pane>>,
    active: usize,
    runtime: Handle,
}

impl Workspace {
    fn new(runtime: Handle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut workspace = Self {
            tabs: vec![],
            active: 0,
            runtime,
        };
        workspace.add(window, cx);
        workspace
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = cx.new(|cx| Pane::new(self.runtime.clone(), window, cx));
        cx.subscribe(&pane, |_, _, _: &Renamed, cx| cx.notify())
            .detach();
        self.tabs.push(pane);
        self.select(self.tabs.len() - 1, window, cx);
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.active != index
            && let Some(previous) = self.tabs.get(self.active)
        {
            previous.update(cx, |pane, cx| pane.select(false, window, cx));
        }
        self.active = index;
        self.tabs[index].update(cx, |pane, cx| pane.select(true, window, cx));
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tabs = TabBar::new("sessions")
            .underline()
            .small()
            .selected_index(self.active)
            .on_click(cx.listener(|this, i: &usize, window, cx| this.select(*i, window, cx)));
        for pane in &self.tabs {
            tabs = tabs.child(Tab::new().label(pane.read(cx).title()));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Workspace")
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.add(window, cx)))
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
                    .child(
                        Button::new("new-tab")
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .accessibility_label("新建标签页")
                            .tooltip("新建标签页 · Ctrl+Shift+T")
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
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
                    .child(self.tabs[self.active].clone()),
            )
    }
}

fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-t", NewTab, Some("Workspace")),
        KeyBinding::new("ctrl-shift-w", CloseTab, Some("Workspace")),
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
                window_bounds: Some(WindowBounds::centered(None, size(px(940.), px(640.)), cx)),
                window_min_size: Some(size(px(455.), px(420.))),
                ..Default::default()
            };
            let opening = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title(NAME);
                cx.new(|cx| Workspace::new(handle, window, cx))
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
