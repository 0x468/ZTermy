use std::cell::Cell;

use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, IndexPath, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        command::{Command, CommandItem, CommandState},
        dialog::DialogEntrance,
        label::Label,
        live_region::LiveRegion,
    },
    prelude::FluentBuilder,
    *,
};

use super::{SessionTab, Shell, TabContent, Workspace};

impl SessionTab {
    fn switch_item(&self, current: bool, query: &SharedString, cx: &App) -> CommandItem {
        let title = self.caption(cx);
        let number = self.number();
        let (icon, alias) = match &self.content {
            TabContent::Ssh(_) => (IconName::Globe, "ssh"),
            TabContent::Local(tab) => {
                let alias = match tab.read(cx).shell {
                    Shell::Cmd => "cmd.exe",
                    Shell::PowerShell => "pwsh",
                };
                (IconName::SquareTerminal, alias)
            }
        };
        let (icon, detail) = if let Some(reason) = self.end_reason(cx) {
            (IconName::Ban, Some(SharedString::from(reason.to_owned())))
        } else {
            (icon, self.custom_name.as_ref().and(self.source()).cloned())
        };
        let query = query.clone();
        CommandItem::new()
            .label(self.details(self.numbered(&title), " · ", cx))
            .keywords([alias])
            .checked(current)
            .child(move |_, cx| {
                let muted = cx.theme().muted_foreground;
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(Icon::new(icon.clone()).small().text_color(muted))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Label::new(title.clone())
                                    .highlights(query.clone())
                                    .min_w_0()
                                    .truncate(),
                            )
                            .when_some(number, |row, n| {
                                row.child(
                                    Label::new(format!("· {n}"))
                                        .id("number")
                                        .highlights(query.clone())
                                        .flex_shrink_0(),
                                )
                            }),
                    )
                    .when_some(detail.clone(), |row, detail| {
                        row.child(
                            Label::new(detail)
                                .id("detail")
                                .highlights(query.clone())
                                .text_xs()
                                .text_color(muted)
                                .max_w(relative(0.46))
                                .truncate(),
                        )
                    })
            })
    }
}

impl Workspace {
    pub(super) fn switch_button(cx: &mut Context<Self>) -> Button {
        Button::new("switch-tab")
            .ghost()
            .small()
            .icon(IconName::LayoutDashboard)
            .accessibility_label("切换标签页")
            .tooltip("切换标签页 · Ctrl+Shift+P")
            // An exiting dialog can take focus before Button's bubble handler.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_click(cx.listener(|this, _, window, cx| this.switch_tabs(window, cx)))
    }

    pub(super) fn switch_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_name.is_some() {
            self.commit_tab_name(window, cx);
            self.tabs[self.active].activate(window, cx);
        }
        let owner = cx.entity();
        let connecting = match &self.tabs[self.active].content {
            TabContent::Ssh(pane) if pane.read(cx).pending.is_some() => Some(pane.clone()),
            _ => None,
        };
        let state = cx.new(|cx| CommandState::new(window, cx));
        let opening = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if opening.replace(false) {
                let selected = IndexPath::new(owner.read(cx).active);
                window.focus(&state.focus_handle(cx), cx);
                let state = state.clone();
                window.defer(cx, move |window, cx| {
                    state.update(cx, |state, cx| {
                        state.set_selected_index(Some(selected), window, cx)
                    });
                });
            }
            let workspace = owner.read(cx);
            let query = state.read(cx).query(cx);
            let items = workspace
                .tabs
                .iter()
                .enumerate()
                .map(|(index, tab)| tab.switch_item(index == workspace.active, &query, cx));
            let owner = owner.clone();
            let list = Command::new(&state)
                .aria_label("切换标签页")
                .placeholder("搜索标签页")
                .large()
                .bordered(false)
                .rounded(cx.theme().radius_lg)
                .max_h(px(288.).min(window.viewport_size().height * 0.68))
                .items(items)
                .empty(|_, _, cx| {
                    LiveRegion::new("no-matching-tabs", "没有匹配的标签页")
                        .w_full()
                        .py_4()
                        .text_sm()
                        .text_center()
                        .text_color(cx.theme().muted_foreground)
                })
                .on_confirm(move |path, window, cx| {
                    window.close_dialog(cx);
                    owner.update(cx, |this, cx| this.select(path.row, window, cx));
                });
            dialog
                .close_button(false)
                .entrance(DialogEntrance::FadeSlide)
                .when_some(connecting.clone(), |dialog, pane| {
                    dialog.on_close(move |_, window, cx| {
                        // The login can replace the control that opened this dialog.
                        if pane.read(cx).pending.is_none() {
                            let pane = pane.clone();
                            window.defer(cx, move |window, cx| {
                                pane.update(cx, |pane, cx| pane.focus_after_login(window, cx));
                            });
                        }
                    })
                })
                .w(px(540.))
                .p_0()
                .child(list)
        });
    }
}
