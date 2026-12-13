use std::collections::VecDeque;

use gpui_kit::{
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        label::Label,
        scroll::ScrollableElement,
    },
    prelude::FluentBuilder,
    *,
};

use super::{ActiveTransfer, Files, TransferNotice};
use crate::app::theme::text_tooltip;

const RECENT_LIMIT: usize = 12;

pub(super) enum TransferEvent {
    Started(Entity<ActiveTransfer>),
    Finished(TransferNotice),
}
impl EventEmitter<TransferEvent> for Files {}

impl Files {
    pub(in crate::app) fn track_transfers(
        &mut self,
        center: Entity<TransferCenter>,
        title: SharedString,
        cx: &mut Context<Self>,
    ) {
        let files = cx.entity();
        let source = files.entity_id();
        center.update(cx, |_, cx| {
            cx.subscribe(
                &files,
                move |center, _, event: &TransferEvent, cx| match event {
                    TransferEvent::Started(active) => {
                        center.start(source, title.clone(), active, cx)
                    }
                    TransferEvent::Finished(notice) => {
                        let status = match notice {
                            TransferNotice::Completed(_) => "已完成".into(),
                            TransferNotice::Error(message) => message.clone().into(),
                            TransferNotice::CheckStaging(staging) => staging.to_string().into(),
                        };
                        center.finish(source, status, cx);
                    }
                },
            )
            .detach();
            cx.observe_release(&files, move |center, _, cx| {
                center.finish(source, "来源已关闭".into(), cx);
            })
            .detach();
        });
    }
}

// Files owns the cancellation sender. Keeping a task here must not delay its drop.
pub(super) struct ActiveRow {
    source: EntityId,
    pub host: SharedString,
    pub title: SharedString,
    pub label: SharedString,
    pub cancel: SharedString,
    active: WeakEntity<ActiveTransfer>,
}

impl Render for ActiveRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(active) = self.active.upgrade() else {
            return div();
        };
        active.read(cx).view(self.active.clone(), Some(self), cx)
    }
}

struct Record {
    id: EntityId,
    host: SharedString,
    title: SharedString,
    status: SharedString,
    summary: SharedString,
}

impl Record {
    fn view(&self, cx: &App) -> impl IntoElement + use<> {
        div()
            .id(("transfer-result", self.id))
            .role(Role::Label)
            .aria_value(self.summary.clone())
            .tooltip(text_tooltip(self.summary.clone()))
            .flex_none()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .truncate()
                    .text_ellipsis_middle()
                    .text_sm()
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(div().min_w_0().flex_1().truncate().child(self.host.clone()))
                    .child(
                        div()
                            .max_w(relative(0.55))
                            .truncate()
                            .child(self.status.clone()),
                    ),
            )
    }
}

pub(in crate::app) struct TransferCenter {
    active: Vec<Entity<ActiveRow>>,
    recent: VecDeque<Record>,
}

impl TransferCenter {
    pub fn new() -> Self {
        Self {
            active: Vec::new(),
            recent: VecDeque::new(),
        }
    }

    fn start(
        &mut self,
        source: EntityId,
        host: SharedString,
        active: &Entity<ActiveTransfer>,
        cx: &mut Context<Self>,
    ) {
        let row = cx.new(|cx| {
            cx.observe(active, |_, _, cx| cx.notify()).detach();
            let title = active.read(cx).remote_title.clone();
            let label: SharedString = format!("{host} · {title}").into();
            ActiveRow {
                source,
                host,
                title,
                cancel: format!("取消传输 · {label}").into(),
                label,
                active: active.downgrade(),
            }
        });
        self.active.insert(0, row);
        cx.notify();
    }

    fn finish(&mut self, source: EntityId, status: SharedString, cx: &mut Context<Self>) {
        let Some(index) = self
            .active
            .iter()
            .position(|row| row.read(cx).source == source)
        else {
            return;
        };
        let row = self.active.remove(index);
        let task = row.read(cx);
        self.recent.push_front(Record {
            id: row.entity_id(),
            host: task.host.clone(),
            title: task.title.clone(),
            summary: format!("{status} · {}", task.label).into(),
            status,
        });
        self.recent.truncate(RECENT_LIMIT);
        cx.notify();
    }
}

impl Render for TransferCenter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = div().size_full().flex().flex_col();
        if self.active.is_empty() && self.recent.is_empty() {
            return panel.child(
                Label::new("暂无传输")
                    .m_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            );
        }
        panel
            .child(
                div()
                    .id("transfer-list")
                    .min_h_0()
                    .flex_1()
                    .children(self.active.iter().cloned())
                    .children(self.recent.iter().map(|record| record.view(cx)))
                    .overflow_y_scrollbar(),
            )
            .when(!self.recent.is_empty(), |panel| {
                panel.child(
                    div().flex().justify_end().px_2().py_1().child(
                        Button::new("clear-transfers")
                            .ghost()
                            .small()
                            .label("清除记录")
                            .on_click(cx.listener(|center, _, _, cx| {
                                center.recent.clear();
                                cx.notify();
                            })),
                    ),
                )
            })
    }
}
