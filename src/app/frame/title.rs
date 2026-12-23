use std::sync::Arc;

use gpui_kit::{
    base::actions::{SelectLeft, SelectRight},
    component::{
        ActiveTheme, Icon, Selectable, Sizable, TitleBar, WindowExt,
        button::{Button, ButtonVariants},
        kbd::Kbd,
        menu::{ContextMenuExt, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};

use super::{APP_MARK, Section, Workspace};
use crate::app::{OpenSettings, SwitchTab};

impl Workspace {
    pub(in crate::app) fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let width = window.viewport_size().width;
        let current = self.tabs[self.active].current();
        let ready = current.ready(cx);
        let wide = width >= px(760.);
        // Reserve a draggable gap after the last menu even at minimum width.
        let search_width = (width * 0.35).min(width - px(400.)).min(px(410.)).floor();
        let show_source = current.alias().is_some()
            && current.source().is_some()
            && (self.tabs[self.active].sessions.len() == 1 || self.shown_tool().is_some());
        let compact = search_width < px(112.);
        let caption = if compact {
            "切换".into()
        } else if show_source {
            current.source_title()
        } else {
            "切换标签页".into()
        };
        let theme = cx.theme();
        let search = Button::new("switch-tab")
            .small()
            .ghost()
            .when(compact, |button| button.px_1())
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
            .child(self.menu_trigger(Section::Appearance, "外观", cx))
            .child(self.menu_trigger(Section::About, "关于", cx));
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
                    .child(
                        img(Arc::clone(&APP_MARK))
                            .size(px(18.))
                            .mr_1p5()
                            .flex_none(),
                    )
                    .child(menus)
                    .child(self.caption_area(cx))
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
                            // Keep terminal focus even while a closing dialog still intercepts bubbling.
                            .capture_any_mouse_down(|_, window, _| window.prevent_default())
                            .when(ready, |row| row.child(self.layout_controls(wide, cx)))
                            .child(self.pin_button(cx))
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

    fn pin_button(&self, cx: &Context<Self>) -> Button {
        let (label, icon) = if self.window_pinned {
            (
                "取消置顶",
                Icon::default()
                    .path(crate::app::assets::PIN_FILLED)
                    .text_color(cx.theme().primary),
            )
        } else {
            ("置顶当前窗口", Icon::new(gpui_kit::assets::IconName::Pin))
        };
        Button::new("window-pin")
            .small()
            .ghost()
            .tab_stop(false)
            .icon(icon)
            .selected(self.window_pinned)
            .toggled(self.window_pinned)
            .accessibility_label(label)
            .tooltip(label)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_window_pin(window, cx)))
    }

    fn caption_area(&self, cx: &Context<Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        let pinned = self.window_pinned;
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
                let pin_owner = owner.clone();
                menu.item(
                    PopupMenuItem::new("最小化").on_click(|_, window, _| window.minimize_window()),
                )
                .item(zoom)
                .separator()
                .item(PopupMenuItem::new("窗口置顶").checked(pinned).on_click(
                    move |_, window, cx| {
                        let _ = pin_owner.update(cx, |this, cx| this.toggle_window_pin(window, cx));
                    },
                ))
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
}
