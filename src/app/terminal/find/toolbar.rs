use std::time::Duration;

use gpui_kit::{
    assets::IconName as Asset,
    component::{
        ActiveTheme, Disableable, IconName, Selectable, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        live_region::LiveRegion,
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    FindBar, Options, Search, Terminal,
    floating::{Floating, Placement},
};

impl FindBar {
    fn status(&self, total: usize) -> String {
        if self.too_long {
            "查找内容过长".to_owned()
        } else if let Some(current) = self.active {
            format!("{} / {total}", current + 1)
        } else if self.search.is_some() {
            "无匹配".to_owned()
        } else {
            String::new()
        }
    }

    fn query(&self, layout: Placement, options: Options, cx: &Context<Terminal>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_0p5()
            .flex_1()
            .min_w_0()
            .when(layout.stacked, |row| row.w_full())
            .child(Floating::grip(layout, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.field).small().aria_label("查找终端内容")),
            )
            .child(
                Button::new("find-case")
                    .ghost()
                    .small()
                    .icon(Asset::CaseSensitive)
                    .selected(options.case_sensitive)
                    .accessibility_label("区分大小写")
                    .tooltip("区分大小写")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.find_options.case_sensitive ^= true;
                        view.refine_find(window, cx);
                    })),
            )
            .child(
                Button::new("find-word")
                    .ghost()
                    .small()
                    .icon(Asset::WholeWord)
                    .selected(options.whole_word)
                    .accessibility_label("全字匹配")
                    .tooltip("全字匹配")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.find_options.whole_word ^= true;
                        view.refine_find(window, cx);
                    })),
            )
    }

    fn results(&self, layout: Placement, options: Options, cx: &Context<Terminal>) -> Div {
        let total = self.search.as_ref().map_or(0, Search::count);
        let status = self.status(total);
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .gap_0p5()
            .when(layout.stacked, |row| row.w_full())
            .when(!status.is_empty(), |row| {
                row.child(
                    LiveRegion::new("find-count", status)
                        .text_xs()
                        .px_0p5()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .child(
                Button::new("find-prev")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronUp)
                    .accessibility_label("上一个匹配")
                    .tooltip("上一个匹配 · Shift+Enter")
                    .disabled(total == 0)
                    .on_click(cx.listener(|view, _, window, cx| view.step_find(true, window, cx))),
            )
            .child(
                Button::new("find-next")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronDown)
                    .accessibility_label("下一个匹配")
                    .tooltip("下一个匹配 · Enter")
                    .disabled(total == 0)
                    .on_click(cx.listener(|view, _, window, cx| view.step_find(false, window, cx))),
            )
            .child(options.menu(cx))
            .child(
                Button::new("find-close")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .accessibility_label("关闭查找")
                    .tooltip("关闭查找 · Esc")
                    .on_click(cx.listener(|view, _, window, cx| view.close_find(window, cx))),
            )
    }
}

impl Options {
    fn menu(self, cx: &Context<Terminal>) -> impl IntoElement {
        let owner = cx.weak_entity();
        Button::new("find-options")
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .accessibility_label("查找选项")
            .tooltip("查找选项")
            .dropdown_menu(move |menu, window, cx| {
                let fade = owner.clone();
                let delay = owner.clone();
                let reset = owner.clone();
                menu.item(PopupMenuItem::new("闲置淡化").checked(self.fade).on_click(
                    move |_, _, cx| {
                        let _ = fade.update(cx, |view, cx| {
                            view.find_options.fade ^= true;
                            cx.notify();
                        });
                    },
                ))
                .submenu("淡化延迟", window, cx, move |mut menu, _, _| {
                    for secs in [3, 5, 10] {
                        let owner = delay.clone();
                        let duration = Duration::from_secs(secs);
                        menu = menu.item(
                            PopupMenuItem::new(format!("{secs} 秒"))
                                .checked(self.delay == duration)
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |view, cx| {
                                        view.find_options.delay = duration;
                                        view.find_options.fade = true;
                                        cx.notify();
                                    });
                                }),
                        );
                    }
                    menu
                })
                .separator()
                .item(
                    PopupMenuItem::new("重置位置")
                        .disabled(self.position.is_none())
                        .on_click(move |_, _, cx| {
                            let _ = reset.update(cx, |view, cx| {
                                view.find_options.position = None;
                                cx.notify();
                            });
                        }),
                )
            })
            .on_open_change(cx.listener(|view, open: &bool, _, cx| {
                if let Some(find) = &mut view.find {
                    find.floating.menu_open = *open;
                    cx.notify();
                }
            }))
    }
}

impl Terminal {
    fn refine_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let find = self.find.as_mut().unwrap();
        find.resume = true;
        window.focus(&find.field.focus_handle(cx), cx);
        let query = find.field.read(cx).value();
        self.set_find_query(&query, cx);
    }

    pub(in crate::app) fn find_toolbar(
        &mut self,
        area: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let find = self.find.as_mut()?;
        let layout = Placement::new(area);
        let options = self.find_options;
        let location = find.floating.position(layout, options, window);
        let focused = find.has_focus(window, cx);
        let opacity = find.floating.opacity(options, focused, window, cx);
        Some(
            div()
                .id("terminal-find")
                .absolute()
                .left(location.x)
                .top(location.y)
                .w(layout.size.width)
                .h(layout.size.height)
                .occlude()
                .role(Role::Toolbar)
                .aria_label("终端查找")
                .track_focus(&find.focus)
                .when(!find.field.read(cx).is_composing(), |bar| {
                    bar.key_context("TerminalFind")
                })
                .flex()
                .items_center()
                .when(layout.stacked, |bar| bar.flex_col())
                .gap_0p5()
                .p(px(4.))
                .rounded(cx.theme().radius_lg)
                .shadow_md()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().popover)
                .text_color(cx.theme().popover_foreground)
                .opacity(opacity)
                .capture_key_down(cx.listener(Terminal::find_key))
                .on_hover(cx.listener(Floating::hover))
                .child(find.query(layout, options, cx))
                .child(find.results(layout, options, cx))
                .into_any_element(),
        )
    }
}
