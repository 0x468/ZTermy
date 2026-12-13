use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Selectable, Sizable,
        button::{Button, ButtonGroup, ButtonVariants},
        clipboard::Clipboard,
        input::Input,
        label::Label,
        scroll::ScrollableElement,
        spinner::Spinner,
    },
    prelude::FluentBuilder,
};

use super::{form::destination, *};
use crate::app::{pane::Session, theme::text_tooltip};

impl Session {
    pub(in crate::app::pane) fn forward_button(
        &self,
        focus: FocusHandle,
        narrow: bool,
        cx: &App,
    ) -> Button {
        let count = self
            .forwards
            .as_ref()
            .map_or(0, |panel| panel.read(cx).entries.len());
        let title = if count > 0 {
            format!("端口转发 · {count}")
        } else {
            "端口转发".into()
        };
        Button::new("show-forwards")
            .ghost()
            .tab_stop(false)
            .icon(IconName::ArrowLeftRight)
            .selected(count > 0)
            .accessibility_label("端口转发")
            .when(!narrow, |button| button.label(title.clone()))
            .tooltip(title)
            .on_click(move |_, window, cx| {
                focus.focus(window, cx);
                focus.dispatch_action(&OpenForwards, window, cx);
            })
    }
}

impl Forwards {
    fn selector(&self, cx: &mut Context<Self>) -> ButtonGroup {
        ButtonGroup::new("forward-type").small().w_full().children(
            [Mode::Local, Mode::Remote, Mode::Dynamic].map(|mode| {
                Button::new(mode.label())
                    .flex_grow(1.)
                    .label(mode.label())
                    .selected(self.mode == mode)
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.mode = mode;
                        panel.error = None;
                        cx.notify();
                    }))
            }),
        )
    }

    fn fields(&self, cx: &App) -> Div {
        let remote = self.mode == Mode::Remote;
        let row = |label: &'static str| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(px(68.)).text_sm().child(label))
        };
        let port = |field: &Entity<InputState>, label: &'static str| {
            div().w(px(100.)).child(Input::new(field).aria_label(label))
        };
        let origin = row(if remote {
            "远端监听"
        } else {
            "本机监听"
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(if remote {
                        IconName::Server
                    } else {
                        IconName::Monitor
                    })
                    .small()
                    .text_color(cx.theme().muted_foreground),
                )
                .child("127.0.0.1"),
        )
        .child(port(&self.listen, "监听端口"));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .text_sm()
            .child(origin)
            .map(|body| {
                if self.mode == Mode::Dynamic {
                    body.child(row("协议").h(px(32.)).child("SOCKS5"))
                } else {
                    body.child(
                        row(if remote {
                            "本机目标"
                        } else {
                            "远端目标"
                        })
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(Input::new(&self.host).aria_label("目标主机")),
                        )
                        .child(port(&self.port, "目标端口")),
                    )
                }
            })
    }

    fn entry(entry: &Entry, cx: &mut Context<Self>) -> Div {
        let mode = Mode::from_kind(&entry.rule.kind);
        let row = div()
            .h(px(52.))
            .flex()
            .items_center()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .text_xs()
                    .flex_none()
                    .text_color(cx.theme().muted_foreground)
                    .child(mode.label()),
            );
        let id = entry.id;
        let State::Running {
            port,
            active,
            last_error,
        } = entry.state
        else {
            let starting = matches!(entry.state, State::Starting);
            return row
                .child(Spinner::new().small())
                .child(
                    Label::new(if starting {
                        "正在启动…"
                    } else {
                        "正在停止…"
                    })
                    .flex_1()
                    .text_sm(),
                )
                .when(starting, |row| {
                    row.child(Self::stop(id, "取消启动".into(), cx).tooltip("取消启动"))
                });
        };
        let address = format!("127.0.0.1:{port}");
        let target = destination(&entry.rule.kind);
        let route: SharedString = format!("{address} → {target}").into();
        row.child(
            div()
                .id(("route", id))
                .min_w_0()
                .flex_1()
                .tooltip(text_tooltip(route.clone()))
                .child(
                    div()
                        .truncate()
                        .text_ellipsis_middle()
                        .text_sm()
                        .child(route),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{active} 个连接"))
                        .when_some(last_error, |row, reason| {
                            row.child(
                                div()
                                    .text_color(cx.theme().danger)
                                    .child(Label::new(reason)),
                            )
                        }),
                ),
        )
        .child(
            Clipboard::new(("copy-forward", id))
                .accessibility_label(format!("复制监听地址 · {port}"))
                .tooltip("复制监听地址")
                .value(address),
        )
        .child(Self::stop(id, format!("停止转发 · {port}"), cx))
    }

    fn stop(id: usize, label: String, cx: &mut Context<Self>) -> Button {
        Button::new(("stop-forward", id))
            .ghost()
            .small()
            .icon(IconName::CircleStop)
            .accessibility_label(label)
            .tooltip("停止转发")
            .on_click(cx.listener(move |panel, _, _, cx| {
                if let Some(entry) = panel.entries.iter_mut().find(|entry| entry.id == id) {
                    entry.handle.stop();
                    entry.state = State::Stopping;
                    cx.notify();
                }
            }))
    }
}

impl Render for Forwards {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.connection.is_none() {
            return div().child(Label::new("会话已结束").text_sm());
        }
        let height = (window.viewport_size().height - px(314.)).clamp(px(52.), px(208.));
        let submit = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .when_some(self.error.clone(), |row, error| {
                        row.child(Label::new(error).text_sm().text_color(cx.theme().danger))
                    }),
            )
            .child(
                Button::new("start-forward")
                    .primary()
                    .label("启动转发")
                    .on_click(cx.listener(|panel, _, _, cx| panel.start(cx))),
            );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.selector(cx))
            .child(self.fields(cx))
            .child(submit)
            .when(!self.entries.is_empty(), |body| {
                body.child(
                    div()
                        .id("forward-list")
                        .max_h(height)
                        .children(self.entries.iter().map(|entry| Self::entry(entry, cx)))
                        .overflow_y_scrollbar(),
                )
            })
    }
}
