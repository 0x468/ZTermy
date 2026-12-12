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

use super::SavedView;
use crate::app::pane::Pane;

pub(super) const ROW_HEIGHT: Pixels = px(48.);

impl Pane {
    pub(super) fn saved_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<Div> {
        let disabled = self.pending.is_some() || self.saved_busy(cx);
        let muted = cx.theme().muted_foreground;
        range
            .map(|index| {
                let entry = self.saved_list.row(index);
                let login = entry.clone();
                let edit = entry.clone();
                let title = entry.title();
                let edit_label = format!("编辑 {title}");
                let (icon, method) = if entry.key_path().is_some() {
                    (IconName::KeyRound, "私钥登录")
                } else {
                    (IconName::LockKeyhole, "密码登录")
                };
                let selected = matches!(
                    &self.saved_view,
                    SavedView::List(Some(current)) if current.same_account(entry)
                );
                let open_login = matches!(
                    &self.saved_view,
                    SavedView::Open(current) if current.same_account(entry)
                );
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
                            .child(entry.host_label()),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(muted)
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(entry.endpoint.user.clone()),
                            )
                            .when(entry.endpoint.port != 22, |line| {
                                line.child(
                                    div()
                                        .flex_shrink_0()
                                        .child(format!(":{}", entry.endpoint.port)),
                                )
                            }),
                    );
                let open = Button::new(("open-saved", index))
                    .ghost()
                    .w_full()
                    .h(ROW_HEIGHT - px(6.))
                    .when(selected, |button| button.track_focus(&self.saved_row_focus))
                    .when(open_login, |button| button.bg(cx.theme().list_active))
                    .icon(Icon::new(icon).text_color(if open_login {
                        cx.theme().ring
                    } else {
                        muted
                    }))
                    .tooltip(format!("{title} · {method}"))
                    .accessibility_label(title)
                    .child(identity)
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
                div()
                    .group("saved-row")
                    .h(ROW_HEIGHT)
                    .w_full()
                    .pl_1()
                    .pr_4()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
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
