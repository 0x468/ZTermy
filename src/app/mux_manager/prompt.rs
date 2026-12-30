use std::rc::Rc;

use gpui_kit::component::{
    button::{Button, ButtonVariant, ButtonVariants},
    dialog::DialogId,
    input::Input,
    label::Label,
};
use ztermy::ssh::mux::{Occupied, validate_window_name};

use super::*;

pub(in crate::app) fn confirm_takeover(
    name: SessionName,
    clients: usize,
    window: &mut Window,
    cx: &mut App,
    confirm: impl FnOnce(&mut App) + 'static,
) -> DialogId {
    let confirm = Rc::new(Cell::new(Some(confirm)));
    window.open_dialog(cx, move |dialog, window, cx| {
        let accept = confirm.clone();
        let cancel = confirm.clone();
        dialog
            .centered()
            .w(px(388.).min(window.viewport_size().width - px(40.)))
            .entrance(DialogEntrance::FadeSlide)
            .title("接管 tmux 会话？")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        Label::new(name.to_string())
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        Label::new(format!("将断开 {clients} 个客户端，保留远端窗口和进程。"))
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .on_close(move |_, _, _| {
                cancel.take();
            })
            .footer(
                div()
                    .flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-takeover")
                            .label("取消")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("confirm-takeover")
                            .primary()
                            .label("接管并连接")
                            .on_click(move |_, window, cx| {
                                if let Some(confirm) = accept.take() {
                                    window.close_dialog(cx);
                                    confirm(cx);
                                }
                            }),
                    ),
            )
    })
}

impl Manager {
    pub(super) fn takeover(&self, key: Identity, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|r| r.info.identity() == key) else {
            return;
        };
        let info = row.info.clone();
        let panel = cx.weak_entity();
        confirm_takeover(info.name.clone(), info.attached, window, cx, move |cx| {
            let _ = panel.update(cx, |manager, cx| {
                manager.send(Operation::Open(Request::TakeOver(Occupied::new(info))), cx);
            });
        });
    }

    pub(super) fn confirm_end(
        &self,
        info: &SessionInfo,
        target: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = cx.weak_entity();
        let (title, detail, op) = match target {
            Selection::All => (
                "结束远端会话？",
                format!("「{}」中的所有窗口和进程都将关闭。", info.name),
                Operation::End(info.clone()),
            ),
            Selection::Window(id, _) => {
                let view = info.views.iter().find(|w| w.id == id).unwrap();
                let consequence = if info.windows == 1 {
                    "会话也将结束。"
                } else {
                    ""
                };
                (
                    "结束远端窗口？",
                    format!(
                        "「{}」中窗口 {} · {} 的所有窗格都将关闭。{consequence}",
                        info.name, view.index, view.name
                    ),
                    Operation::Change(info.clone(), Change::KillWindow(id)),
                )
            }
            Selection::Pane(id) => {
                let (view, pane) = info
                    .views
                    .iter()
                    .find_map(|view| view.panes.iter().find(|p| p.id == id).map(|p| (view, p)))
                    .unwrap();
                let consequence = match (view.panes.len(), info.windows) {
                    (1, 1) => "窗口和会话也将结束。",
                    (1, _) => "所在窗口也将关闭。",
                    _ => "",
                };
                (
                    "结束远端窗格？",
                    format!(
                        "「{}」中窗格 {}.{} · {} 的进程将终止。{consequence}",
                        info.name, view.index, pane.index, pane.command
                    ),
                    Operation::Change(info.clone(), Change::KillPane(id)),
                )
            }
        };
        window.open_alert_dialog(cx, move |dialog, window, _| {
            let panel = panel.clone();
            let op = op.clone();
            dialog
                .confirm()
                .centered()
                .width(px(388.).min(window.viewport_size().width - px(40.)))
                .entrance(DialogEntrance::FadeSlide)
                .title(title)
                .description(format!("{detail}未保存的内容会丢失。"))
                .cancel_text("取消")
                .ok_text("确认结束")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = panel.update(cx, |manager, cx| manager.send(op.clone(), cx));
                    true
                })
        });
    }

    pub(super) fn rename(
        &self,
        info: &SessionInfo,
        target: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = cx.weak_entity();
        let (title, name) = match target {
            Some(id) => (
                "重命名窗口",
                info.views.iter().find(|w| w.id == id).unwrap().name.clone(),
            ),
            None => ("重命名会话", info.name.to_string()),
        };
        let field = cx.new(|cx| InputState::new(window, cx).default_value(name.clone()));
        let first = Cell::new(true);
        let info = info.clone();
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                field.update(cx, |input, cx| {
                    input.focus(window, cx);
                    input.select_all(window, cx);
                });
            }
            let panel = panel.clone();
            let info = info.clone();
            let field = field.clone();
            let old = name.clone();
            dialog
                .confirm()
                .centered()
                .width(px(360.).min(window.viewport_size().width - px(40.)))
                .entrance(DialogEntrance::FadeSlide)
                .title(title)
                .child(Input::new(&field).aria_label(title))
                .cancel_text("取消")
                .ok_text("保存")
                .on_ok(move |_, window, cx| {
                    let value = field.read(cx).value();
                    let name = value.trim();
                    if name == old {
                        return true;
                    }
                    let result = match target {
                        Some(id) => validate_window_name(name)
                            .map(|()| Change::RenameWindow(id, name.to_owned())),
                        None => name.parse().map(Change::RenameSession),
                    };
                    match result {
                        Ok(change) => {
                            let _ = panel.update(cx, |manager, cx| {
                                manager.send(Operation::Change(info.clone(), change), cx)
                            });
                            true
                        }
                        Err(reason) => {
                            window.push_notification(reason.to_string(), cx);
                            window.focus(&field.focus_handle(cx), cx);
                            false
                        }
                    }
                })
        });
    }
}
