use gpui_kit::{
    component::{ActiveTheme, WindowExt, dialog::DialogEntrance},
    *,
};

use super::{Frame, Journal};
use crate::app::{
    TaskTab, Workspace, handoff,
    settings::{self, Startup},
};

pub(in crate::app) fn initial_bounds(frames: &[Frame], cx: &App) -> WindowBounds {
    frames.first().map_or_else(
        || WindowBounds::centered(None, size(px(940.), px(640.)), cx),
        |frame| frame.placement.on_screen(cx),
    )
}

impl Workspace {
    pub(in crate::app) fn start_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(journal) = cx.try_global::<Journal>().filter(|journal| journal.paused) else {
            self.add(window, cx);
            return;
        };
        if settings::preferences(cx).startup == Startup::Restore {
            self.shared.saved.update(cx, |saved, cx| saved.refresh(cx));
            self.restore_history(window, cx);
            return;
        }
        let count = journal.last.iter().map(Frame::count).sum::<usize>();
        self.add(window, cx);
        let owner = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let detail = format!("{count} 个会话将以离线状态打开");
            window.open_alert_dialog(cx, move |dialog, _, cx| {
                let restore = owner.clone();
                let skip = owner.clone();
                dialog
                    .confirm()
                    .title("恢复上次工作区？")
                    .centered()
                    .width(px(352.))
                    .entrance(DialogEntrance::FadeSlide)
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(detail.clone()),
                    )
                    .cancel_text("跳过")
                    .ok_text("恢复")
                    .on_ok(move |_, window, cx| {
                        let _ = restore.update(cx, |view, cx| view.restore_history(window, cx));
                        true
                    })
                    .on_cancel(move |_, window, cx| {
                        let _ = skip.update(cx, |view, cx| view.skip_history(window, cx));
                        true
                    })
            });
        });
    }

    fn skip_history(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.update_global::<Journal, _>(|journal, cx| {
            journal.paused = false;
            journal.write(vec![], cx);
        });
        self.tabs[self.active].current().activate(window, cx);
    }

    fn restore_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let journal = cx.global_mut::<Journal>();
        let snapshot = journal.last.clone();
        let (first_frame, rest) = snapshot.split_first().unwrap();
        journal.paused = !rest.is_empty();
        self.tabs.clear();
        self.restore_frame(first_frame.clone(), window, cx);
        if rest.is_empty() {
            return;
        }
        let mut pending = Vec::with_capacity(rest.len());
        for frame in rest {
            let frame = frame.clone();
            let options = handoff::window_options(frame.placement.on_screen(cx));
            let shared = self.shared.clone();
            let opening = gpui_kit::open_window(options, cx, move |window, cx| {
                handoff::prepare_window(window, cx);
                cx.new(|cx| {
                    let mut workspace = Self::shell(shared, window, cx);
                    workspace.restore_frame(frame, window, cx);
                    workspace
                })
            });
            pending.push(opening);
        }
        // Keep the previous snapshot intact until every OS window has opened.
        let first = window.window_handle();
        cx.spawn(async move |this, cx| {
            for (index, opening) in pending.into_iter().enumerate() {
                if opening.await.is_err() {
                    let _ = first.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |view, cx| {
                            let frame = snapshot[index + 1].clone();
                            view.append_groups(frame, window, cx);
                            cx.notify();
                            window.push_notification("无法新建窗口，标签已合并到此处", cx);
                        });
                    });
                }
            }
            cx.update(|cx| {
                cx.update_global::<Journal, _>(|journal, cx| {
                    journal.paused = false;
                    journal.schedule(cx);
                })
            });
        })
        .detach();
    }

    fn restore_frame(&mut self, frame: Frame, window: &mut Window, cx: &mut Context<Self>) {
        self.active = frame.active;
        self.append_groups(frame, window, cx);
        self.select(self.active, window, cx);
    }

    fn append_groups(&mut self, frame: Frame, window: &mut Window, cx: &mut Context<Self>) {
        for group in frame.tabs {
            let mut sessions = Vec::new();
            let mut focused = 0;
            let tree = group.tree.restore(|leaf| {
                if leaf.focused {
                    focused = sessions.len();
                }
                let session = crate::app::SessionTab::offline(leaf, window, cx);
                let id = session.id();
                sessions.push(session);
                id
            });
            let mut task = TaskTab::restored(sessions, focused, tree, group.panels);
            task.restore = group.restore;
            self.tabs.push(task);
        }
    }
}
