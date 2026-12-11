use gpui_kit::{
    component::{
        Icon, IconName, Sizable,
        input::{Input, InputEvent, InputState},
        menu::PopupMenuItem,
        tab::{Tab, TabBar},
        tooltip::Tooltip,
    },
    *,
};

use super::{NAME, RenameTab, Workspace};

pub(super) struct EditingName {
    index: usize,
    field: Entity<InputState>,
    _events: Subscription,
}

impl EditingName {
    fn tab(&self, label: SharedString, cx: &mut Context<Workspace>) -> Tab {
        let field = self.field.clone();
        let input = Input::new(&field).small().aria_label("标签页名称");
        Tab::new().aria_label(label).child(
            div()
                .w(px(154.))
                .capture_key_down(cx.listener(move |this, key: &KeyDownEvent, window, cx| {
                    if key.keystroke.key == "escape" && !field.read(cx).is_composing() {
                        this.editing_name = None;
                        this.tabs[this.active].activate(window, cx);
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
    pub(super) fn set_session_title(&self, window: &mut Window, cx: &App) {
        let tab = &self.tabs[self.active];
        let source = tab.source_title(cx);
        let title = match (tab.custom_name.as_deref(), source.as_deref()) {
            (Some(name), Some(source)) => format!("{source} · {name} — {NAME}"),
            (Some(label), None) | (None, Some(label)) => format!("{label} — {NAME}"),
            (None, None) => NAME.to_owned(),
        };
        window.set_window_title(&title);
    }

    pub(super) fn edit_tab_name(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_tab_name(window, cx);
        let name = self.tabs[index].name(cx);
        let field = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                this.commit_tab_name(window, cx);
                this.tabs[this.active].activate(window, cx);
            }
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
        let tab = &mut self.tabs[edit.index];
        tab.custom_name = (!name.is_empty() && name != tab.default_name(cx).as_ref())
            .then(|| SharedString::from(name.to_owned()));
        if edit.index == self.active {
            self.set_session_title(window, cx);
        }
        cx.notify();
    }

    pub(super) fn tab_strip(&self, cx: &mut Context<Self>) -> TabBar {
        let owner = cx.weak_entity();
        let mut bar = TabBar::new("sessions")
            .pill()
            .max_width(px(210.))
            .track_scroll(&self.tab_scroll)
            .selected_index(self.active)
            .context_menu(move |index, menu, _, _| {
                let owner = owner.clone();
                menu.item(
                    PopupMenuItem::new("重命名标签页")
                        .action(Box::new(RenameTab))
                        .on_click(move |_, window, cx| {
                            let _ =
                                owner.update(cx, |this, cx| this.edit_tab_name(index, window, cx));
                        }),
                )
            });
        for (index, session) in self.tabs.iter().enumerate() {
            let label = session.caption(cx);
            let tab = if let Some(edit) = self
                .editing_name
                .as_ref()
                .filter(|edit| edit.index == index)
            {
                edit.tab(label, cx)
            } else {
                let mut tooltip = session
                    .custom_name
                    .as_ref()
                    .and_then(|name| {
                        session
                            .source_title(cx)
                            .map(|source| format!("{name}\n{source}").into())
                    })
                    .unwrap_or_else(|| label.clone());
                let tab = if let Some(reason) = session.end_reason(cx) {
                    tooltip = format!("{tooltip}\n{reason}").into();
                    Tab::new()
                        .aria_label(format!("{label} · {reason}"))
                        .child(Icon::new(IconName::Ban).small().mr_1p5())
                        .child(div().min_w_0().truncate().child(label))
                } else {
                    Tab::new().label(label)
                };
                tab.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.select(index, window, cx);
                        if event.click_count() == 2 {
                            this.edit_tab_name(index, window, cx);
                        }
                    }))
            };
            bar = bar.child(tab);
        }
        bar
    }
}
