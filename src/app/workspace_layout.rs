mod arrangement;
mod compact;
mod drag;
mod resize;
mod tabs;
#[cfg(test)]
mod tests;
mod view;

use arrangement::{Dock, Plan, Region};
pub(super) use arrangement::{PanelLayout, Tool};

use std::{fs, io::ErrorKind, path::Path};

use gpui_kit::{
    component::{
        IconName, Selectable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    Pane, SeparatePane, TogglePaneZoom, TogglePanels, Workspace, splits::Edge, workbench::SplitPane,
};

pub(super) struct DockState {
    pub(super) activity: super::grip::Activity,
    bounds: Bounds<Pixels>,
    grips: [FocusHandle; 3],
    tabs: [ScrollHandle; 3],
    content: [FocusHandle; 3],
    terminals: FocusHandle,
    narrow: bool,
    anchor: Pixels,
}

impl DockState {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let content = Tool::all().map(|_| cx.focus_handle());
        let terminals = cx.focus_handle();
        // Buttons and dividers can take focus before a tab change. Remember
        // the last input area when entering it, while its identity is clear.
        for (area, terminal) in [(&terminals, true), (&content[Tool::Files as usize], false)] {
            cx.on_focus_in(area, window, move |this, _, cx| {
                if let Some(pane) = this.tabs[this.active].current().ssh() {
                    pane.update(cx, |pane, _| pane.resume_terminal = terminal);
                }
            })
            .detach();
        }
        Self {
            activity: super::grip::Activity::default(),
            bounds: Bounds::default(),
            content,
            terminals,
            tabs: Dock::ALL.map(|_| ScrollHandle::new()),
            narrow: false,
            grips: Dock::ALL.map(|_| cx.focus_handle().tab_stop(true)),
            anchor: px(0.),
        }
    }
}

impl PanelLayout {
    fn load(directory: &Path) -> anyhow::Result<Self> {
        let bytes = match fs::read(directory.join("layout.json")) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            result => result?,
        };
        let mut prefs: Self = serde_json::from_slice(&bytes)?;
        prefs.validate()?;
        Ok(prefs)
    }

    fn save(self, directory: &Path) -> anyhow::Result<()> {
        fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(&mut file, &self)?;
        file.persist(directory.join("layout.json"))?;
        Ok(())
    }
}

impl Workspace {
    pub(super) fn load_defaults(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(directory) = self.shared.saved.read(cx).directory().map(Path::to_owned) else {
            return;
        };
        let worker = cx
            .background_executor()
            .spawn(async move { PanelLayout::load(&directory) });
        cx.spawn_in(window, async move |owner, cx| {
            let result = worker.await;
            let _ = owner.update_in(cx, |this, window, cx| match result {
                Ok(prefs) if prefs != this.shared.defaults.get() => {
                    for tab in &mut this.tabs {
                        if tab.panels == this.shared.defaults.get() {
                            tab.panels = prefs;
                            tab.sync_panel(window, cx);
                        }
                    }
                    this.shared.defaults.set(prefs);
                    cx.notify();
                }
                Ok(_) => {}
                Err(err) => window.push_notification(format!("读取默认布局失败 · {err}"), cx),
            });
        })
        .detach();
    }

    fn save_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = self.tabs[self.active].panels;
        let directory = self.shared.saved.read(cx).directory().map(Path::to_owned);
        let worker = cx
            .background_executor()
            .spawn(async move { prefs.save(&directory?) });
        let defaults = self.shared.defaults.clone();
        cx.spawn_in(window, async move |_, cx| match worker.await {
            Ok(()) => defaults.set(prefs),
            Err(err) => {
                let _ = cx.update(|window, cx| {
                    window.push_notification(format!("保存默认布局失败 · {err}"), cx)
                });
            }
        })
        .detach();
    }

    fn set_layout(&mut self, prefs: PanelLayout, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        if Pane::narrow(window) {
            let next = prefs.available(tab.current().ssh().is_some());
            tab.compact_tool = next
                .compact()
                .filter(|&tool| !tab.panels.visible(tool))
                .or_else(|| tab.compact_tool.filter(|&tool| next.visible(tool)));
        }
        tab.panels = prefs;
        tab.sync_panel(window, cx);
        tab.current().activate(window, cx);
        cx.notify();
    }

    pub(super) fn toggle_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        if !tab.current().ready(cx) {
            return;
        }
        let layout = tab.panels;
        let ssh = tab.current().ssh().is_some();
        let next = if !layout.pure(ssh) {
            tab.restore = Some(layout);
            layout.hide()
        } else if let Some(previous) = tab.restore.take() {
            previous
        } else if ssh {
            layout.toggle_status()
        } else {
            return;
        };
        self.set_layout(next, window, cx);
    }

    pub(super) fn layout_controls(&self, wide: bool, cx: &Context<Self>) -> Div {
        let task = &self.tabs[self.active];
        let layout = task.panels;
        let ssh = task.current().ssh().is_some();
        let toggle = |dock: Dock, icon, name: &'static str| {
            let next = layout.toggle_dock(dock, ssh)?;
            Some(
                Button::new(("dock-toggle", dock as usize))
                    .small()
                    .ghost()
                    .tab_stop(false)
                    .icon(icon)
                    .selected(layout.available(ssh).dock_open(dock))
                    .tooltip(name)
                    .accessibility_label(name)
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.set_layout(next, window, cx)),
                    ),
            )
        };
        div()
            .key_context("LayoutControls")
            .flex()
            .items_center()
            .gap_0p5()
            .when(wide, |row| {
                row.children(toggle(
                    Dock::Left,
                    gpui_kit::assets::IconName::PanelLeft,
                    "切换左侧栏",
                ))
            })
            .child(self.layout_button(cx))
            .when(wide, |row| {
                row.children(toggle(
                    Dock::Bottom,
                    gpui_kit::assets::IconName::PanelBottom,
                    "切换底部面板",
                ))
                .children(toggle(
                    Dock::Right,
                    gpui_kit::assets::IconName::PanelRight,
                    "切换右侧栏",
                ))
            })
    }

    fn layout_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        let trigger = self.layout_trigger.clone();
        Button::new("layout")
            .small()
            .ghost()
            .icon(IconName::LayoutDashboard)
            .tooltip("自定义布局")
            .accessibility_label("自定义布局")
            .track_focus(&self.layout_trigger)
            .on_click(move |event, window, cx| {
                // The popover already handles physical mouse-down.
                if !matches!(event, ClickEvent::Mouse(_)) {
                    trigger.dispatch_action(
                        &base::actions::Confirm { secondary: false },
                        window,
                        cx,
                    );
                }
            })
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let view = owner.upgrade().unwrap();
                let workspace = view.read(cx);
                let task = &workspace.tabs[workspace.active];
                let layout = task.panels;
                let ssh = task.current().ssh().is_some();
                let pure = layout.pure(ssh);
                let item = |name: &'static str, next: PanelLayout| {
                    let owner = owner.clone();
                    PopupMenuItem::new(name).on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| this.set_layout(next, window, cx));
                    })
                };
                let save = owner.clone();
                menu.when(task.current().can_duplicate(cx), |menu| {
                    menu.menu("向右拆分", Box::new(SplitPane(Edge::Right)))
                        .menu("向下拆分", Box::new(SplitPane(Edge::Bottom)))
                })
                .when(task.sessions.len() > 1, |menu| {
                    menu.menu(task.zoom_label(), Box::new(TogglePaneZoom))
                        .menu("移至独立标签", Box::new(SeparatePane))
                })
                .separator()
                .item(
                    item("主机目录", layout.toggle(Tool::Hosts))
                        .checked(layout.visible(Tool::Hosts)),
                )
                .when(ssh, |menu| {
                    menu.item(
                        item("远端文件栏", layout.toggle(Tool::Files))
                            .checked(layout.visible(Tool::Files)),
                    )
                })
                .item(
                    item("文件传输", layout.toggle(Tool::Transfers))
                        .checked(layout.visible(Tool::Transfers)),
                )
                .when(ssh, |menu| {
                    menu.item(item("状态栏", layout.toggle_status()).checked(layout.status))
                })
                .menu_with_check_and_disabled(
                    "纯终端",
                    pure,
                    Box::new(TogglePanels),
                    pure && !ssh && task.restore.is_none(),
                )
                .separator()
                .item(item("恢复默认布局", workspace.shared.defaults.get()))
                .item(
                    PopupMenuItem::new("设为新标签默认布局")
                        .disabled(layout == workspace.shared.defaults.get())
                        .on_click(move |_, window, cx| {
                            let _ = save.update(cx, |this, cx| this.save_defaults(window, cx));
                        }),
                )
            })
    }
}
