use std::time::Duration;

use gpui_kit::*;

use super::{Preview, Workspace};
use crate::app::TaskTab;

// Only the rendered task and the drop target change. Switching the active
// session here would steal keyboard focus and cancel an in-flight image paste.
impl Workspace {
    pub(in crate::app) fn displayed_index(&self) -> usize {
        self.preview_tab
            .and_then(|id| self.task_index(id))
            .unwrap_or(self.active)
    }

    pub(in crate::app) fn displayed_task(&self) -> &TaskTab {
        &self.tabs[self.displayed_index()]
    }
}

#[derive(Default)]
pub(in crate::app) struct TabHover {
    pending: Option<(EntityId, Task<()>)>,
    shown: Option<WeakEntity<Workspace>>,
}

impl TabHover {
    pub(in crate::app) fn restore(&mut self, cx: &mut App) {
        if let Some(owner) = self.shown.take() {
            let _ = owner.update(cx, |view, cx| {
                view.preview_tab = None;
                cx.notify();
            });
        }
    }

    pub(in crate::app) fn track(
        &mut self,
        target: Option<(WeakEntity<Workspace>, EntityId)>,
        cx: &mut Context<Preview>,
    ) {
        let Some((owner, id)) = target else {
            self.pending = None;
            return;
        };
        if self.pending.as_ref().is_some_and(|(tab, _)| *tab == id) {
            return;
        }
        let delay = cx.background_executor().timer(Duration::from_millis(400));
        let task = cx.spawn(async move |preview, cx| {
            delay.await;
            let _ = preview.update(cx, |preview, cx| {
                preview.hover.restore(cx);
                let _ = owner.update(cx, |view, cx| {
                    if view.tabs[view.active].current().id() != id {
                        view.preview_tab = Some(id);
                        preview.hover.shown = Some(cx.weak_entity());
                        cx.notify();
                    }
                });
            });
        });
        self.pending = Some((id, task));
    }
}
