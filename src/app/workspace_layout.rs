use std::{fs, io::ErrorKind, path::Path};

use super::pane::split;
use gpui_kit::{
    component::{
        IconName, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};
use serde::{Deserialize, Serialize};

use super::{Pane, SeparatePane, TogglePanels, Workspace, splits::Edge};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct PanelLayout {
    pub files: bool,
    pub width: f32,
    pub status: bool,
}

impl Default for PanelLayout {
    fn default() -> Self {
        Self {
            files: false,
            width: split::DEFAULT.into(),
            status: true,
        }
    }
}

impl PanelLayout {
    pub fn apply(self, pane: &Entity<Pane>, window: &mut Window, cx: &mut App) {
        pane.update(cx, |pane, cx| {
            pane.apply_layout(self.files, px(self.width), window, cx)
        });
    }

    fn load(directory: &Path) -> anyhow::Result<Self> {
        let bytes = match fs::read(directory.join("layout.json")) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            result => result?,
        };
        let mut prefs: Self = serde_json::from_slice(&bytes)?;
        prefs.width = prefs.width.clamp(split::MIN.into(), split::MAX.into());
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
        let Ok(directory) = self.saved.read(cx).directory().map(Path::to_owned) else {
            return;
        };
        let worker = cx
            .background_executor()
            .spawn(async move { PanelLayout::load(&directory) });
        cx.spawn_in(window, async move |owner, cx| {
            let result = worker.await;
            let _ = owner.update_in(cx, |this, window, cx| match result {
                Ok(prefs) if prefs != this.defaults => {
                    for tab in &mut this.tabs {
                        if tab.layout(cx) == this.defaults {
                            tab.apply(prefs, window, cx);
                        }
                    }
                    this.defaults = prefs;
                    cx.notify();
                }
                Ok(_) => {}
                Err(err) => window.push_notification(format!("读取默认布局失败 · {err}"), cx),
            });
        })
        .detach();
    }

    fn save_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = self.tabs[self.active].layout(cx);
        let directory = self.saved.read(cx).directory().map(Path::to_owned);
        let worker = cx
            .background_executor()
            .spawn(async move { prefs.save(&directory?) });
        cx.spawn_in(window, async move |owner, cx| {
            let result = worker.await;
            let _ = owner.update_in(cx, |this, window, cx| match result {
                Ok(()) => {
                    this.defaults = prefs;
                    cx.notify();
                }
                Err(err) => window.push_notification(format!("保存默认布局失败 · {err}"), cx),
            });
        })
        .detach();
    }

    fn set_layout(&mut self, prefs: PanelLayout, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        tab.apply(prefs, window, cx);
        tab.current().activate(window, cx);
        cx.notify();
    }

    pub(super) fn toggle_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[self.active];
        if tab.current().ssh().is_none() || !tab.current().ready(cx) {
            return;
        }
        let layout = tab.layout(cx);
        let next = if layout.files || layout.status {
            tab.restore = Some(layout);
            PanelLayout {
                files: false,
                status: false,
                ..layout
            }
        } else {
            tab.restore.take().unwrap_or(PanelLayout {
                status: true,
                ..layout
            })
        };
        self.set_layout(next, window, cx);
    }

    pub(super) fn layout_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        let trigger = self.layout_trigger.clone();
        Button::new("layout")
            .small()
            .ghost()
            .icon(IconName::PanelBottom)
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
                let layout = task.layout(cx);
                let split = |name: &'static str, edge: Edge| {
                    let owner = owner.clone();
                    PopupMenuItem::new(name).on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| this.split_current(edge, window, cx));
                    })
                };
                let item = |name: &'static str, next: PanelLayout| {
                    let owner = owner.clone();
                    PopupMenuItem::new(name).on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| this.set_layout(next, window, cx));
                    })
                };
                let save = owner.clone();
                menu.when(task.current().can_duplicate(cx), |menu| {
                    menu.item(split("向右拆分", Edge::Right))
                        .item(split("向下拆分", Edge::Bottom))
                })
                .when(task.sessions.len() > 1, |menu| {
                    menu.menu("移至独立标签", Box::new(SeparatePane))
                })
                .when(task.current().ssh().is_some(), |menu| {
                    menu.separator()
                        .item(
                            item(
                                "远端文件栏",
                                PanelLayout {
                                    files: !layout.files,
                                    ..layout
                                },
                            )
                            .checked(layout.files),
                        )
                        .item(
                            item(
                                "状态栏",
                                PanelLayout {
                                    status: !layout.status,
                                    ..layout
                                },
                            )
                            .checked(layout.status),
                        )
                        .menu_with_check(
                            "纯终端",
                            !layout.files && !layout.status,
                            Box::new(TogglePanels),
                        )
                        .separator()
                        .item(item("恢复默认布局", workspace.defaults))
                        .item(
                            PopupMenuItem::new("设为新标签默认布局")
                                .disabled(layout == workspace.defaults)
                                .on_click(move |_, window, cx| {
                                    let _ =
                                        save.update(cx, |this, cx| this.save_defaults(window, cx));
                                }),
                        )
                })
            })
    }
}
