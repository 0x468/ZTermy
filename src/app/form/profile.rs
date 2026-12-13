use std::collections::HashSet;

use gpui_kit::{
    assets::IconName,
    base::{MotionReveal, spring},
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputContentType, InputState},
        label::Label,
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};

use super::{LoginLayout, Pane, SavedView};

pub(super) fn parse_tags(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.split(|c: char| c.is_whitespace() || matches!(c, ',' | '，'))
        .map(|tag| tag.trim_start_matches('#'))
        .filter(|tag| !tag.is_empty() && seen.insert(tag.to_lowercase()))
        .map(str::to_owned)
        .collect()
}

impl LoginLayout {
    pub(super) fn column(self) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .when(self == Self::Compact, |body| body.gap_2())
    }

    pub(super) fn disclosure(
        self,
        row: Div,
        id: &'static str,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Pane>,
        fields: impl FnOnce(bool, &mut Context<Pane>) -> Div,
    ) -> Div {
        let progress = spring(
            id,
            f32::from(open),
            cx.theme().motion_tokens().spring_control,
            window,
            cx,
        );
        // Include the gap in the measured content so it collapses with the fields.
        div()
            .flex()
            .flex_col()
            .child(row)
            .when(open || progress != 0., |body| {
                let content = fields(open && progress >= 1., cx).w_full().when_else(
                    self == Self::Compact,
                    |row| row.pt_2(),
                    |row| row.pt_3(),
                );
                body.child(MotionReveal::new(id, progress, content.into_any_element()))
            })
    }

    pub(super) fn input(
        self,
        field: &Entity<InputState>,
        label: &'static str,
        busy: bool,
    ) -> Input {
        Input::new(field)
            .aria_label(label)
            .disabled(busy)
            .when(self == Self::Compact, |field| field.small())
    }

    pub(super) fn pair(self, first: (&'static str, Input), second: (&'static str, Input)) -> Div {
        let column = |field: Div| div().flex_1().min_w_0().child(field);
        if self == Self::Stacked {
            div()
                .flex()
                .gap_3()
                .child(column(self.field(first.0, first.1)))
                .child(column(self.field(second.0, second.1)))
        } else {
            self.field(
                first.0,
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(first.1))
                    .child(Label::new(second.0).text_sm())
                    .child(div().flex_1().min_w_0().child(second.1)),
            )
        }
    }
}

impl Pane {
    fn group_picker(&self) -> impl IntoElement + use<> {
        let saved = self.saved.clone();
        let field = self.form.group.clone();
        Button::new("select-connection-group")
            .ghost()
            .xsmall()
            .icon(IconName::ChevronDown)
            .accessibility_label("选择分组")
            .tooltip("选择分组")
            .dropdown_menu(move |menu, _, cx| {
                let selected = field.read(cx).value();
                let mut menu = menu
                    .accessibility_label("选择分组")
                    .min_w(px(160.))
                    .scrollable(true);
                for group in std::iter::once(String::new()).chain(saved.read(cx).groups()) {
                    let field = field.clone();
                    let label = if group.is_empty() {
                        "未分组"
                    } else {
                        &group
                    };
                    menu = menu.item(
                        PopupMenuItem::new(label.to_owned())
                            .checked(selected.trim() == group)
                            .on_click(move |_, window, cx| {
                                field.update(cx, |input, cx| {
                                    input.replace_all(group.clone(), window, cx)
                                });
                            }),
                    );
                }
                menu
            })
    }

    pub(super) fn address_fields(
        &self,
        layout: LoginLayout,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let form = &self.form;
        let stacked = layout == LoginLayout::Stacked;
        let muted = cx.theme().muted_foreground;
        let prefix = |name| Icon::new(name).small().text_color(muted);
        let pane = cx.entity();
        let host = layout
            .input(&form.host, "主机", busy)
            .when(stacked, |field| field.prefix(prefix(IconName::Globe)))
            .on_paste(move |item, window, cx| {
                pane.update(cx, |pane, cx| pane.paste_address(item, window, cx))
            });
        let port = div()
            .w(px(72.))
            .child(layout.input(&form.port, "端口", busy));
        div()
            .flex()
            .items_end()
            .gap_3()
            .child(div().flex_1().min_w_0().child(layout.field("主机", host)))
            .child(if stacked {
                layout.field("端口", port)
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Label::new("端口").text_sm())
                    .child(port)
            })
    }

    pub(super) fn profile_fields(
        &self,
        layout: LoginLayout,
        busy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let form = &self.form;
        let stacked = layout == LoginLayout::Stacked;
        let editing = matches!(self.saved_view, SavedView::Edit(_));
        let trigger = || {
            Button::new("organization")
                .ghost()
                .icon(IconName::Tags)
                .accessibility_label("分组和标签")
                .when_else(
                    stacked,
                    |button| button.label("分组和标签"),
                    |button| button.xsmall().tooltip("分组和标签"),
                )
                .toggled(form.organization_open)
                .disabled(busy)
                .on_click(cx.listener(|pane, _, _, cx| {
                    pane.activate_manual_form();
                    pane.form.organization_open = !pane.form.organization_open;
                    cx.notify();
                }))
        };
        let name = layout.input(&form.name, "连接名称", busy);
        let row = if stacked {
            div()
                .flex()
                .items_end()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(layout.field("连接名称", name)),
                )
                .when(!editing, |row| row.child(trigger()))
        } else {
            let user = layout
                .input(&form.user, "用户名", busy)
                .content_type(InputContentType::Username);
            layout.pair(("用户名", user), ("名称", name.suffix(trigger())))
        };
        let organization = || {
            let group = layout
                .input(&form.group, "分组", busy)
                .when(!busy, |field| field.suffix(self.group_picker()));
            layout.pair(
                ("分组", group),
                ("标签", layout.input(&form.tags, "标签", busy)),
            )
        };
        if stacked && editing {
            return layout.column().child(row).child(organization());
        }
        layout.disclosure(
            row,
            "organization-fields",
            form.organization_open,
            window,
            cx,
            |_, _| organization(),
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pasted_hashtags_round_trip_without_duplicate_filters() {
        let tags = super::parse_tags(" #华东，##DB  db, ,#运维 # 华东 ");
        assert_eq!(tags, ["华东", "DB", "运维"]);
        assert_eq!(super::parse_tags(&tags.join(", ")), tags);
    }
}
