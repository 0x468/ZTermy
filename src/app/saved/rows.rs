use std::ops::Range;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::profiles::Login;

use super::SavedView;
use crate::app::pane::Pane;

pub(super) const ROW_HEIGHT: Pixels = px(48.);

pub(super) fn login_button(
    index: usize,
    entry: &Login,
    title: String,
    open_login: bool,
    cx: &App,
) -> Button {
    let muted = cx.theme().muted_foreground;
    let (icon, method) = match (entry.key_path().is_some(), entry.protected.is_some()) {
        (true, true) => (IconName::KeyRound, "私钥已导入"),
        (true, false) => (IconName::KeyRound, "私钥文件"),
        (false, true) => (IconName::LockKeyhole, "密码已保存"),
        (false, false) => (IconName::LockKeyhole, "连接时输入密码"),
    };
    let (primary, secondary) = if entry.name.is_empty() {
        (entry.host_label(), entry.endpoint.user.clone())
    } else {
        (
            entry.name.clone(),
            format!("{}@{}", entry.endpoint.user, entry.host_label()),
        )
    };
    let identity = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_start()
        .child(
            div()
                .w_full()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(primary),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(muted)
                .child(div().min_w_0().truncate().child(secondary))
                .when(entry.endpoint.port != 22, |line| {
                    line.child(
                        div()
                            .flex_shrink_0()
                            .child(format!(":{}", entry.endpoint.port)),
                    )
                }),
        );
    Button::new(("open-saved", index))
        .ghost()
        .w_full()
        .h(ROW_HEIGHT - px(6.))
        .when(open_login, |button| button.bg(cx.theme().list_active))
        .icon(Icon::new(icon).text_color(if open_login { cx.theme().ring } else { muted }))
        .tooltip(format!("{title} · {method}"))
        .accessibility_label(title)
        .child(identity)
}

pub(super) fn login_row() -> Div {
    div()
        .h(ROW_HEIGHT)
        .w_full()
        .pl_1()
        .pr_4()
        .min_w_0()
        .flex()
        .items_center()
        .gap_1()
}

impl Pane {
    pub(super) fn saved_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<Div> {
        let disabled = self.pending.is_some() || self.saved_busy(cx);
        let muted = cx.theme().muted_foreground;
        range
            .map(|index| {
                let entry = self.saved_list.row(index);
                let login = entry.clone();
                let edit = entry.clone();
                let title = entry.display_title();
                let edit_label = format!("编辑 {title}");
                let selected = matches!(
                    &self.saved_view,
                    SavedView::List(Some(current)) if current.same_account(entry)
                );
                let open_login = matches!(
                    &self.saved_view,
                    SavedView::Open(current) if current.same_account(entry)
                );
                let open = login_button(index, entry, title, open_login, cx)
                    .when(selected, |button| button.track_focus(&self.saved_row_focus))
                    .disabled(disabled)
                    .on_click(cx.listener(move |pane, _, window, cx| {
                        pane.choose_saved(&login, false, window, cx)
                    }));
                let settings = Button::new(("edit-saved", index))
                    .ghost()
                    .small()
                    .flex_shrink_0()
                    .when(!selected && !open_login, |button| {
                        button
                            .opacity(0.)
                            .group_hover("saved-row", |style| style.opacity(1.))
                            .focus(|style| style.opacity(1.))
                    })
                    .icon(Icon::new(IconName::Pencil).text_color(muted))
                    .tooltip(format!("{edit_label} · F2"))
                    .accessibility_label(edit_label)
                    .disabled(disabled)
                    .on_click(cx.listener(move |pane, _, window, cx| {
                        pane.choose_saved(&edit, true, window, cx)
                    }));
                login_row()
                    .group("saved-row")
                    .on_key_down(cx.listener(move |pane, event: &KeyDownEvent, window, cx| {
                        let key = &event.keystroke;
                        if !disabled && key.key == "f2" && key.modifiers == Modifiers::default() {
                            let login = pane.saved_list.row(index).clone();
                            pane.choose_saved(&login, true, window, cx);
                            cx.stop_propagation();
                        } else {
                            pane.navigate_saved(index, event, window, cx)
                        }
                    }))
                    .child(div().flex_1().min_w_0().child(open))
                    .child(settings)
            })
            .collect()
    }
}
