use std::{collections::VecDeque, path::Path, sync::Arc};

use gpui_kit::{
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        label::Label,
        scroll::ScrollableElement,
    },
    prelude::FluentBuilder,
    *,
};

use super::{ActiveTransfer, Files};
use crate::app::{
    row_list::RowList,
    theme::{text_tooltip, warn},
};

const RECENT_LIMIT: usize = 12;

pub(super) enum TransferEvent {
    Started(Entity<ActiveTransfer>),
    Finished(TransferResult),
}
impl EventEmitter<TransferEvent> for Files {}

#[derive(Clone)]
pub(super) struct TransferResult {
    pub status: SharedString,
    pub selection: Option<SharedString>,
    pub download: Option<DownloadLocation>,
}

impl Files {
    pub(in crate::app) fn track_transfers(
        &mut self,
        center: Entity<TransferCenter>,
        title: SharedString,
        cx: &mut Context<Self>,
    ) {
        self.host = title.clone();
        let files = cx.entity();
        let source = files.entity_id();
        center.update(cx, |_, cx| {
            cx.subscribe(
                &files,
                move |center, _, event: &TransferEvent, cx| match event {
                    TransferEvent::Started(active) => {
                        center.start(source, title.clone(), active, cx)
                    }
                    TransferEvent::Finished(result) => {
                        center.finish(source, Some(result), cx);
                    }
                },
            )
            .detach();
            cx.observe_release(&files, move |center, _, cx| {
                center.finish(source, None, cx);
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
    pub list_focus: FocusHandle,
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

#[derive(Clone)]
pub(super) struct DownloadLocation {
    path: Arc<Path>,
    label: SharedString,
}

impl DownloadLocation {
    pub fn new(path: &Arc<Path>) -> Self {
        Self {
            path: path.clone(),
            label: format!("在文件夹中显示 · {}", path.display()).into(),
        }
    }

    pub fn button(&self, id: impl Into<ElementId>) -> Button {
        let path = self.path.clone();
        Button::new(id)
            .ghost()
            .small()
            .icon(IconName::FolderOpen)
            .accessibility_label(self.label.clone())
            .tooltip(self.label.clone())
            .on_click(move |_, window, cx| {
                let path = path.clone();
                let check = cx.background_spawn(async move { path.is_file().then_some(path) });
                window
                    .spawn(cx, async move |cx| {
                        let file = check.await;
                        let _ = cx.update(|window, cx| match file {
                            Some(path) => cx.reveal_path(&path),
                            None => warn::<Self>("找不到已下载的文件，请检查保存位置", window, cx),
                        });
                    })
                    .detach();
            })
    }
}

struct Record {
    id: EntityId,
    host: SharedString,
    title: SharedString,
    status: SharedString,
    summary: SharedString,
    download: Option<DownloadLocation>,
}

impl Record {
    fn view(&self, cx: &App) -> impl IntoElement + use<> {
        let detail = div()
            .id(("transfer-result", self.id))
            .role(Role::Label)
            .aria_value(self.summary.clone())
            .tooltip(text_tooltip(self.summary.clone()))
            .min_w_0()
            .flex_1()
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
            );
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(detail)
            .when_some(self.download.as_ref(), |row, file| {
                row.child(file.button(("reveal-transfer", self.id)))
            })
    }
}

pub(in crate::app) struct TransferCenter {
    focus: FocusHandle,
    active: Vec<Entity<ActiveRow>>,
    recent: VecDeque<Record>,
}

impl TransferCenter {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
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
                list_focus: self.focus.clone(),
                cancel: format!("取消传输 · {label}").into(),
                label,
                active: active.downgrade(),
            }
        });
        self.active.insert(0, row);
        cx.notify();
    }

    fn finish(
        &mut self,
        source: EntityId,
        result: Option<&TransferResult>,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self
            .active
            .iter()
            .position(|row| row.read(cx).source == source)
        else {
            return;
        };
        let row = self.active.remove(index);
        let task = row.read(cx);
        let TransferResult {
            status,
            selection,
            download,
        } = result.cloned().unwrap_or_else(|| TransferResult {
            status: "来源已关闭".into(),
            selection: None,
            download: None,
        });
        let title = selection.unwrap_or_else(|| task.title.clone());
        self.recent.push_front(Record {
            id: row.entity_id(),
            host: task.host.clone(),
            summary: format!("{status} · {} · {title}", task.host).into(),
            title,
            status,
            download,
        });
        self.recent.truncate(RECENT_LIMIT);
        cx.notify();
    }
}

impl Render for TransferCenter {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // An active row can finish under keyboard focus in any open window.
        window.use_keyed_state("transfer-focus", cx, |window, cx| {
            RowList::watch_focus(self.focus.clone(), window, cx)
        });
        let panel = div()
            .track_focus(&self.focus)
            .size_full()
            .min_h_0()
            .flex()
            .flex_col();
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
                    .flex_auto()
                    .children(self.active.iter().cloned())
                    .children(self.recent.iter().map(|record| record.view(cx)))
                    .overflow_y_scrollbar(),
            )
            .when(!self.recent.is_empty(), |panel| {
                panel.child(
                    div().flex().flex_none().justify_end().px_2().py_1().child(
                        Button::new("clear-transfers")
                            .ghost()
                            .small()
                            .label("清除记录")
                            .on_click(cx.listener(|center, _, window, cx| {
                                center.focus.focus(window, cx);
                                center.recent.clear();
                                cx.notify();
                            })),
                    ),
                )
            })
    }
}
