use std::sync::{Arc, LazyLock};

use gpui_kit::{
    base::actions::{SelectLeft, SelectRight},
    component::{
        ActiveTheme, Selectable, Sizable, TitleBar, WindowExt,
        button::{Button, ButtonVariants},
        kbd::Kbd,
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    CloseTab, DetachTab, DuplicateTab, NewCmd, NewPowerShell, NewSftp, NewTab, NextTab,
    OpenForwards, OpenMenu, OpenSettings, PreviousTab, QuickConnect, RenameTab, SeparatePane,
    SwitchTab, Workspace,
};

static APP_MARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let png = include_bytes!("../../resources/branding/mark.png");
    Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec()))
});

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Session,
    Tabs,
    Appearance,
}

impl Section {
    fn adjacent(self, forward: bool) -> Self {
        use Section::*;
        match (self, forward) {
            (Session, true) | (Appearance, false) => Tabs,
            (Tabs, true) | (Session, false) => Appearance,
            (Appearance, true) | (Tabs, false) => Session,
        }
    }
}

pub(super) struct WindowMenu {
    section: Section,
    popup: Entity<PopupMenu>,
    previous: FocusHandle,
    _close: [Subscription; 2],
}

impl Workspace {
    pub(super) fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let width = window.viewport_size().width;
        let current = self.tabs[self.active].current();
        let ready = current.ready(cx);
        let wide = width >= px(760.);
        // Reserve a draggable gap after the last menu even at minimum width.
        let search_width = (width * 0.35).min(width - px(364.)).min(px(410.)).floor();
        let show_source = current.alias().is_some()
            && current.source().is_some()
            && (self.tabs[self.active].sessions.len() == 1 || self.shown_tool().is_some());
        let caption = if show_source {
            current.source_title()
        } else if search_width < px(112.) {
            "切换".into()
        } else {
            "切换标签页".into()
        };
        let theme = cx.theme();
        let search = Button::new("switch-tab")
            .small()
            .ghost()
            .tab_stop(false)
            .accessibility_label("切换标签页")
            .tooltip("切换标签页 · Ctrl+Shift+P\n连接主机 · Ctrl+Shift+H")
            .w(search_width)
            .icon(gpui_kit::assets::IconName::Search)
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(caption),
            )
            .when(wide && !show_source, |button| {
                button.children(Kbd::binding_for_action(
                    &SwitchTab,
                    Some("Workspace"),
                    window,
                ))
            })
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_click(cx.listener(|this, _, window, cx| this.switch_tabs(window, cx)));
        let menus = div()
            .id("main-menu")
            .role(Role::MenuBar)
            .key_context("AppMenuBar")
            .occlude()
            .flex()
            .items_center()
            .on_action(
                cx.listener(|this, _: &SelectLeft, window, cx| this.cycle_menu(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectRight, window, cx| this.cycle_menu(true, window, cx)),
            )
            .child(self.menu_trigger(Section::Session, "会话", cx))
            .child(self.menu_trigger(Section::Tabs, "标签页", cx))
            .child(self.menu_trigger(Section::Appearance, "外观", cx));
        let bar = TitleBar::new()
            .pl_0()
            .border_b_0()
            .bg(cx.theme().tokens.tab_bar)
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .pl_2()
                    .gap_1p5()
                    .child(img(Arc::clone(&APP_MARK)).size(px(18.)).flex_none())
                    .child(menus)
                    .child(Self::caption_area(cx))
                    .child(
                        div()
                            .absolute()
                            .occlude()
                            .left((width - search_width) * 0.5)
                            .child(search),
                    )
                    .child(
                        div()
                            .occlude()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .mr_2()
                            .when(ready, |row| row.child(self.layout_controls(wide, cx)))
                            .child(
                                Button::new("settings")
                                    .small()
                                    .ghost()
                                    .tab_stop(false)
                                    .icon(gpui_kit::assets::IconName::Settings)
                                    .accessibility_label("设置")
                                    .tooltip("设置 · Ctrl+,")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_settings(&OpenSettings, window, cx);
                                    })),
                            ),
                    ),
            );
        // Let the title bar handle dragging first. Its native buttons must not
        // transfer keyboard focus to the workspace underneath.
        div()
            .flex_shrink_0()
            .child(bar)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
    }

    fn caption_area(cx: &Context<Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        div()
            .flex_1()
            .h_full()
            .context_menu(move |menu, window, _| {
                let zoom = if window.is_maximized() {
                    PopupMenuItem::new("还原").on_click(|_, window, cx| {
                        // GPUI's Windows zoom() only requests SW_MAXIMIZE.
                        if window.is_window_active()
                            && let Some(hwnd) = winsafe::HWND::GetActiveWindow()
                            && let Err(err) = hwnd.ShowWindowAsync(winsafe::co::SW::RESTORE)
                        {
                            window.push_notification(format!("还原窗口失败 · {err}"), cx);
                        }
                    })
                } else {
                    PopupMenuItem::new("最大化").on_click(|_, window, _| window.zoom_window())
                };
                let owner = owner.clone();
                menu.item(
                    PopupMenuItem::new("最小化").on_click(|_, window, _| window.minimize_window()),
                )
                .item(zoom)
                .separator()
                .item(
                    PopupMenuItem::new("关闭窗口").on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            if this.should_close_window(window, cx) {
                                window.remove_window();
                            }
                        });
                    }),
                )
            })
    }

    pub(super) fn prepare_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.window_menu.take() {
            window.focus(&menu.previous, cx);
            cx.notify();
        }
        self.finish_rename(window, cx);
    }

    fn menu_trigger(
        &self,
        section: Section,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let menu = self.window_menu.as_ref().filter(|m| m.section == section);
        let trigger = Button::new(("window-trigger", section as usize))
            .ghost()
            .small()
            .px_1p5()
            .tab_stop(false)
            .label(label)
            .accessibility_label(format!("{label}菜单"))
            .selected(menu.is_some())
            // A dialog fading out still covers the title bar and takes focus
            // on bubble. Keep the actual caller for the menu to return to.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.toggle_menu(section, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if !matches!(event, ClickEvent::Mouse(_)) {
                    this.toggle_menu(section, window, cx);
                }
            }));
        div()
            .id(("window-menu", section as usize))
            .relative()
            .child(trigger)
            .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                if *hovered
                    && this
                        .window_menu
                        .as_ref()
                        .is_some_and(|m| m.section != section)
                {
                    this.toggle_menu(section, window, cx);
                }
            }))
            .when_some(menu, |el, menu| {
                el.child(
                    deferred(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .snap_to_window_with_margin(px(6.))
                            .child(div().occlude().top_1().child(menu.popup.clone())),
                    )
                    .with_priority(gpui_kit::base::POPUP_PRIORITY),
                )
            })
    }

    pub(super) fn open_menu(&mut self, _: &OpenMenu, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_menu(Section::Session, window, cx);
    }

    fn cycle_menu(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = &self.window_menu {
            self.toggle_menu(menu.section.adjacent(forward), window, cx);
        }
    }

    fn toggle_menu(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        let previous = if let Some(menu) = self.window_menu.take() {
            if menu.section == section {
                window.focus(&menu.previous, cx);
                cx.notify();
                return;
            }
            menu.previous
        } else {
            self.finish_rename(window, cx);
            window.focused(cx).unwrap_or_else(|| self.focus.clone())
        };
        let task = &self.tabs[self.active];
        let multiple = task.sessions.len() > 1;
        let owner = cx.weak_entity();
        let popup = PopupMenu::build(window, cx, |menu, _, cx| {
            let menu = menu.action_context(previous.clone());
            match section {
                Section::Appearance => {
                    super::settings::menu(menu.accessibility_label("外观"), &self.shared.saved, cx)
                }
                Section::Session => menu
                    .accessibility_label("会话")
                    .menu("新建 SSH 连接", Box::new(NewTab))
                    .menu("新建 SFTP 连接", Box::new(NewSftp))
                    .menu("连接已保存主机…", Box::new(QuickConnect))
                    .separator()
                    .menu("PowerShell", Box::new(NewPowerShell))
                    .menu("命令提示符", Box::new(NewCmd))
                    .when(
                        task.current()
                            .ssh()
                            .is_some_and(|pane| pane.read(cx).can_forward()),
                        |menu| menu.separator().menu("端口转发…", Box::new(OpenForwards)),
                    )
                    .when(
                        task.current().ssh().is_some_and(|pane| {
                            pane.read(cx)
                                .connection_for(super::pane::Purpose::Terminal)
                                .is_some()
                        }),
                        |menu| menu.menu("复用会话…", Box::new(super::OpenMux)),
                    )
                    .when(task.current().can_duplicate(cx), |menu| {
                        menu.separator()
                            .menu("再开一个终端", Box::new(DuplicateTab))
                    }),
                Section::Tabs => menu
                    .accessibility_label("标签页")
                    .menu("切换标签页", Box::new(SwitchTab))
                    .menu("重命名标签页", Box::new(RenameTab))
                    .when(self.tabs.len() > 1, |menu| {
                        menu.separator()
                            .menu("上一个标签页", Box::new(PreviousTab))
                            .menu("下一个标签页", Box::new(NextTab))
                    })
                    .when(multiple, |menu| {
                        menu.menu("移至独立标签", Box::new(SeparatePane))
                    })
                    .when(self.tabs.len() > 1 && task.movable(cx), |menu| {
                        menu.menu("移至新窗口", Box::new(DetachTab))
                    })
                    .separator()
                    .when(multiple, |menu| menu.menu("关闭窗格", Box::new(CloseTab)))
                    .map(|menu| self.close_menu(menu, self.active, &owner)),
            }
        });
        let focus = popup.focus_handle(cx);
        // A command may dismiss the menu without a focus transition, or a
        // workspace shortcut may take focus without activating a menu item.
        let dismiss = cx.subscribe(&popup, |this, _, _: &DismissEvent, cx| {
            this.window_menu = None;
            cx.notify();
        });
        let blur = cx.on_blur(&focus, window, |this, _, cx| {
            this.window_menu = None;
            cx.notify();
        });
        window.focus(&focus, cx);
        self.window_menu = Some(WindowMenu {
            section,
            popup,
            previous,
            _close: [dismiss, blur],
        });
        cx.notify();
    }
}
