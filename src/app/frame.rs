mod title;

use std::sync::{Arc, LazyLock};

use gpui_kit::{
    component::{
        Selectable, Sizable,
        button::{Button, ButtonVariants},
        menu::PopupMenu,
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    CloseTab, DetachTab, DuplicateTab, NewCmd, NewPowerShell, NewSftp, NewTab, NewWsl, NextTab,
    OpenForwards, OpenMenu, PreviousTab, QuickConnect, RenameTab, SeparatePane, SwitchTab,
    Workspace,
};

pub(super) static APP_MARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let png = include_bytes!("../../resources/branding/mark.png");
    Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec()))
});

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Session,
    Tabs,
    Appearance,
    About,
}

impl Section {
    fn adjacent(self, forward: bool) -> Self {
        use Section::*;
        match (self, forward) {
            (Session, true) | (Appearance, false) => Tabs,
            (Tabs, true) | (About, false) => Appearance,
            (Appearance, true) | (Session, false) => About,
            (About, true) | (Tabs, false) => Session,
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
    pub(super) fn prepare_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_peek(cx);
        if let Some(menu) = self.window_menu.take() {
            window.focus(&menu.previous, cx);
            cx.notify();
        }
        self.finish_rename(window, cx);
        // Kit remembers the current focus. Address inputs disappear on blur.
        if let Some(pane) = self.tabs[self.active].current().ssh()
            && let Some(files) = pane.read(cx).file_view()
            && let Some(target) = files.read(cx).address_return(window, cx)
        {
            window.focus(&target, cx);
        }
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
            .px_1()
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
            self.prepare_overlay(window, cx);
            window.focused(cx).unwrap_or_else(|| self.focus.clone())
        };
        let task = &self.tabs[self.active];
        let multiple = task.sessions.len() > 1;
        let owner = cx.weak_entity();
        let popup = PopupMenu::build(window, cx, |menu, _, cx| {
            let menu = menu.action_context(previous.clone());
            match section {
                Section::Appearance => {
                    let menu = super::settings::menu(
                        menu.accessibility_label("外观"),
                        &self.shared.saved,
                        cx,
                    );
                    super::terminal::Terminal::zoom_menu(menu, task.current().terminal_view(cx), cx)
                }
                Section::About => super::about::menu(menu, &owner),
                Section::Session => menu
                    .accessibility_label("会话")
                    .menu("新建 SSH 连接", Box::new(NewTab))
                    .menu("新建 SFTP 连接", Box::new(NewSftp))
                    .menu("连接已保存主机…", Box::new(QuickConnect))
                    .separator()
                    .menu("PowerShell", Box::new(NewPowerShell))
                    .menu("命令提示符", Box::new(NewCmd))
                    .menu("WSL", Box::new(NewWsl))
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
