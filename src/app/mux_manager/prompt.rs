use gpui_kit::component::{button::ButtonVariant, input::Input};
use ztermy::ssh::mux::validate_window_name;

use super::*;

impl Manager {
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
