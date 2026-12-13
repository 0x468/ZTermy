use gpui_kit::{
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
    },
    *,
};

use super::{
    super::{SessionTab, pane::Purpose, profile_menu::Profile},
    Target,
};

pub(in crate::app) struct Offline {
    pub target: Target,
    pub focus: FocusHandle,
}

pub(in crate::app) enum Decision {
    Open,
    Close,
}
impl EventEmitter<Decision> for Offline {}

impl Offline {
    pub fn new(target: Target, cx: &App) -> Self {
        Self {
            target,
            focus: cx.focus_handle(),
        }
    }

    pub fn profile(&self) -> Profile {
        match &self.target {
            Target::Local(shell) => Profile::Local(*shell),
            Target::Remote(remote) if remote.purpose == Purpose::Sftp => Profile::Sftp,
            Target::Remote(_) => Profile::Ssh,
        }
    }

    pub fn state(&self) -> &'static str {
        match self.target {
            Target::Local(_) => "未启动",
            Target::Remote(_) => "未连接",
        }
    }

    pub fn view(page: &Entity<Self>, session: &SessionTab, window: &Window, cx: &App) -> Div {
        let profile = page.read(cx).profile();
        let title = session.name();
        let detail = session.source().filter(|source| *source != &title).cloned();
        let (verb, label) = match profile {
            Profile::Local(shell) => ("启动", format!("启动 {}", shell.name())),
            Profile::Sftp => ("连接", "连接 SFTP".into()),
            _ => ("连接", "连接 SSH".into()),
        };
        let text = |value: SharedString| {
            div()
                .min_w_0()
                .truncate()
                .text_ellipsis_middle()
                .child(value)
        };
        div()
            .key_context("OfflinePane")
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .px_3()
            .gap_1()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .max_w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(profile.icon(cx).large())
                    .child(text(title).font_weight(FontWeight::SEMIBOLD)),
            )
            .child(
                div()
                    .h_5()
                    .max_w_full()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .children(detail.map(text)),
            )
            .child(
                div()
                    .mt_1()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("dismiss-offline")
                            .small()
                            .outline()
                            .w(px(70.))
                            .label("关闭")
                            .accessibility_label("关闭离线窗格")
                            .on_click(
                                window.listener_for(page, |_, _, _, cx| cx.emit(Decision::Close)),
                            ),
                    )
                    .child(
                        Button::new("open-offline")
                            .small()
                            .primary()
                            .w(px(70.))
                            .track_focus(&page.read(cx).focus)
                            .label(verb)
                            .accessibility_label(label)
                            .on_click(
                                window.listener_for(page, |_, _, _, cx| cx.emit(Decision::Open)),
                            ),
                    ),
            )
    }
}
