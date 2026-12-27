use gpui_kit::{
    component::{
        Sizable,
        input::{Input, InputEvent, InputState},
        tab::Tab,
    },
    *,
};

use super::{NAME, Workspace};

pub(super) struct EditingName {
    pub(super) index: usize,
    field: Entity<InputState>,
    _events: Subscription,
}

impl EditingName {
    pub(super) fn tab(&self, label: SharedString, cx: &mut Context<Workspace>) -> Tab {
        let field = self.field.clone();
        let input = Input::new(&field).small().aria_label("标签页名称");
        Tab::new().aria_label(label).child(
            div()
                .w(px(154.))
                .min_w_0()
                .capture_key_down(cx.listener(move |this, key: &KeyDownEvent, window, cx| {
                    if key.keystroke.key == "escape" && !field.read(cx).is_composing() {
                        this.editing_name = None;
                        this.tab_scroll.scroll_to_item(this.active);
                        this.tabs[this.active].current().activate(window, cx);
                        cx.notify();
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .child(input),
        )
    }
}

impl Workspace {
    fn window_caption(&self) -> Option<SharedString> {
        let tab = self.tabs[self.active].current();
        match (tab.alias(), tab.source()) {
            (Some(name), Some(source)) => Some(format!("{source} · {}", tab.numbered(name)).into()),
            (None, None) if tab.number().is_none() => None,
            _ => Some(tab.numbered(&tab.name())),
        }
    }

    pub(super) fn reveal_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_scroll.scroll_to_item(self.active);
        if self.title_pending {
            return;
        }
        // GPUI snapshots the accessible title before render and installs text input after paint.
        self.title_pending = true;
        cx.on_next_frame(window, |this, window, cx| {
            this.title_pending = false;
            if let Some(caption) = this.window_caption() {
                window.set_window_title(&format!("{caption} — {NAME}"));
            } else {
                window.set_window_title(NAME);
            }
            // A key event may already have drawn the new pane before this callback.
            if window.is_a11y_active() {
                cx.notify();
            }
        });
    }

    pub(super) fn finish_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_name.is_some() {
            self.dismiss_peek(cx);
            self.commit_tab_name(window, cx);
            self.tabs[self.active].current().activate(window, cx);
        }
    }

    pub(super) fn edit_tab_name(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_tab_name(window, cx);
        let name = self.tabs[index].current().name();
        let field = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.finish_rename(window, cx),
            InputEvent::Blur => this.commit_tab_name(window, cx),
            _ => {}
        });
        field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        self.editing_name = Some(EditingName {
            index,
            field,
            _events: events,
        });
        self.tab_scroll.scroll_to_item(index);
        cx.notify();
    }

    pub(super) fn commit_tab_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.editing_name.take() else {
            return;
        };
        let value = edit.field.read(cx).value();
        let name = value.trim();
        let tab = self.tabs[edit.index].current_mut();
        tab.custom_name = (!name.is_empty() && name != tab.default_name().as_ref())
            .then(|| SharedString::from(name.to_owned()));
        self.reveal_active_tab(window, cx);
        cx.notify();
    }
}
