mod sizing;

pub(super) use sizing::TabSizing;

use gpui_kit::{
    component::{
        ActiveTheme, ElementExt, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        menu::PopupMenuItem,
        tab::{Tab, TabBar},
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    CloseTab, DetachTab, DuplicateTab, FindChanged, MoveTabLeft, MoveTabRight, RenameTab, Shell,
    Workspace, profile_menu::Profile, tab_order::DraggedTab, terminal::Terminal, theme,
};

const FIT_TAB_WIDTH: Pixels = px(164.);
pub(super) const TAB_STRIP_HEIGHT: Pixels = px(34.);
type TabCommand = fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>);

impl Workspace {
    fn active_find_bar(
        &mut self,
        terminal: Option<&Entity<Terminal>>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // Reading the terminal on every frame makes the whole workspace depend
        // on every output packet. A hidden bar only needs its opening event.
        if let Some((id, _)) = &self.waiting_for_find
            && terminal.is_some_and(|term| term.entity_id() == *id)
        {
            return None;
        }
        self.waiting_for_find = None;
        let terminal = terminal?;
        let bar = terminal.update(cx, |view, cx| view.find_toolbar(cx));
        if bar.is_none() {
            let opened = cx.subscribe(terminal, |this, _, _: &FindChanged, cx| {
                this.waiting_for_find = None;
                cx.notify();
            });
            self.waiting_for_find = Some((terminal.entity_id(), opened));
        }
        bar
    }

    pub(super) fn toolbar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tabs[self.active].current();
        let terminal = if tab.ready(cx) && self.shown_tool().is_none() {
            tab.terminal_view(cx)
        } else {
            None
        };
        let find = self.active_find_bar(terminal.as_ref(), cx);
        // Leave room for the query beside the result count and three actions.
        let find_width = (window.viewport_size().width * 0.48).clamp(px(250.), px(410.));
        let tabs = self.tab_strip(cx);
        let owner = cx.entity();
        div()
            .flex()
            .items_center()
            .h(TAB_STRIP_HEIGHT)
            .bg(cx.theme().tokens.tab_bar)
            .gap_1()
            .px_2()
            .child(
                div()
                    .id("session-strip")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_end()
                    .child(Self::wheel_switch(
                        |this, previous| Self::wheel_index(this.active, this.tabs.len(), previous),
                        Self::select,
                        cx,
                    ))
                    .child(tabs)
                    .on_drop(cx.listener(Self::drop_tab))
                    .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                        if !inside && this.hold_tab_slots {
                            this.hold_tab_slots = false;
                            this.tab_scroll.scroll_to_item(this.target_tab());
                            cx.notify();
                        }
                    }))
                    .on_prepaint(move |bounds, window, cx| {
                        Self::size_tab_strip(&owner, bounds.size.width, window, cx);
                    }),
            )
            .when_some(terminal, |bar, terminal| {
                if let Some(find) = find {
                    let search = div().w(find_width).flex_shrink_0().child(find);
                    return bar.child(
                        search.when(self.tabs[self.active].sessions.len() > 1, |area| {
                            Self::pane_navigation(area, cx)
                        }),
                    );
                }
                bar.child(
                    Button::new("find-terminal")
                        .ghost()
                        .small()
                        .icon(IconName::Search)
                        .accessibility_label("查找终端内容")
                        .tooltip("查找终端内容 · Ctrl+Shift+F / Ctrl+Shift+F3")
                        .on_click(move |_, window, cx| {
                            terminal.update(cx, |view, cx| view.open_find(window, cx))
                        }),
                )
            })
            .child(
                Button::new("new-tab")
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .accessibility_label("新建标签页")
                    .tooltip("新建 SSH 连接 · Ctrl+Shift+T")
                    .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
            )
            .child(self.profile_menu.render(&self.focus))
    }

    fn close_button(&self, index: usize, title: &str, cx: &mut Context<Self>) -> Button {
        let tooltip = format!("关闭 {title}");
        let (id, label) = if index == self.active {
            ("close-tab", "关闭标签页".to_owned())
        } else {
            ("close-hovered-tab", tooltip.clone())
        };
        Button::new(id)
            .ghost()
            .xsmall()
            .tab_stop(false)
            .icon(IconName::Close)
            .accessibility_label(label)
            .tooltip(tooltip)
            // A press on the button must not arm the tab's click or drag.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                // Keep the next close target under a stationary pointer.
                this.hold_tab_slots =
                    index + 1 < this.tabs.len() && matches!(event, ClickEvent::Mouse(_));
                cx.stop_propagation();
                this.close(index, window, cx);
            }))
    }

    fn session_tab(&self, index: usize, width: Pixels, cx: &mut Context<Self>) -> Tab {
        let task = &self.tabs[index];
        let session = task.current();
        let label = session.caption(cx);
        if let Some(edit) = self
            .editing_name
            .as_ref()
            .filter(|edit| edit.index == index)
        {
            return edit.tab(label, cx);
        }

        let mut title = session.numbered(&label);
        let tooltip = session.details(title.clone(), "\n", cx);
        let profile = session.profile(cx);
        let icon = if let Some(reason) = session.end_reason(cx) {
            title = format!("{title} · {reason}").into();
            Icon::new(IconName::Ban)
                .small()
                .text_color(cx.theme().muted_foreground)
        } else if task.sessions.len() > 1 {
            Icon::new(IconName::PanelRight).small()
        } else {
            profile.icon(cx)
        };
        let label = match profile {
            Profile::Local(shell) if width < FIT_TAB_WIDTH && session.custom_name.is_none() => {
                match shell {
                    Shell::PowerShell => "PS".into(),
                    Shell::Cmd => "CMD".into(),
                }
            }
            _ => label,
        };
        let active = index == self.active;
        let hovered = self.hovered_tab == Some(index);
        let caption = div()
            .id(("tab-caption", session.id()))
            .tooltip(theme::text_tooltip(tooltip))
            .flex()
            .flex_auto()
            .min_w_0()
            .items_center()
            .child(div().flex_shrink_0().mr_1p5().child(icon))
            .when(!active && !hovered, |row| {
                row.text_color(cx.theme().tab_foreground)
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(label),
            )
            .when_some(session.number(), |row, number| {
                row.child(div().flex_shrink_0().ml_1().child(format!("· {number}")))
            });
        let tab = Tab::new().child(caption);
        let tab = if active || hovered {
            tab.suffix(self.close_button(index, &title, cx))
        } else if width < FIT_TAB_WIDTH {
            tab
        } else {
            // Natural-width tabs need a placeholder so hovering doesn't move neighbors.
            tab.suffix(div().size_5())
        };
        tab.when(self.tabs.len() > 1 || task.movable(cx), |tab| {
            DraggedTab::new(session.id(), false, cx).attach(
                tab,
                title.clone(),
                self.tab_scroll.clone(),
            )
        })
        // Defer activation to click so starting a drag keeps the current input focus.
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .aria_label(title)
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.select(index, window, cx);
            if event.click_count() == 2 {
                this.edit_tab_name(index, window, cx);
            }
        }))
    }

    fn tab_strip(&self, cx: &mut Context<Self>) -> TabBar {
        let width = self.tab_sizing.limit;
        let owner = cx.weak_entity();
        let mut bar = TabBar::new("sessions")
            .folder()
            .w_full()
            .max_width(width)
            .track_scroll(&self.tab_scroll)
            .selected_index(self.active)
            .context_menu(move |index, menu, _, cx| {
                let Some(view) = owner.upgrade() else {
                    return menu;
                };
                let tabs = &view.read(cx).tabs;
                let item = |label: &'static str, action: Box<dyn Action>, run: TabCommand| {
                    let owner = owner.clone();
                    PopupMenuItem::new(label)
                        .action(action)
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| run(this, index, window, cx));
                        })
                };
                menu.item(item(
                    "重命名标签页",
                    Box::new(RenameTab),
                    Self::edit_tab_name,
                ))
                .when(tabs[index].current().can_duplicate(cx), |menu| {
                    menu.item(item(
                        "再开一个终端",
                        Box::new(DuplicateTab),
                        Self::duplicate,
                    ))
                })
                .when(tabs.len() > 1, |menu| {
                    menu.separator()
                        .item(
                            item("向左移动", Box::new(MoveTabLeft), |this, ix, _, cx| {
                                this.shift_tab(ix, -1, cx)
                            })
                            .disabled(index == 0),
                        )
                        .item(
                            item("向右移动", Box::new(MoveTabRight), |this, ix, _, cx| {
                                this.shift_tab(ix, 1, cx)
                            })
                            .disabled(index + 1 == tabs.len()),
                        )
                })
                .when(tabs.len() > 1 && tabs[index].movable(cx), |menu| {
                    menu.item(item("移至新窗口", Box::new(DetachTab), Self::detach_tab))
                })
                .separator()
                .item(item("关闭标签页", Box::new(CloseTab), Self::close))
            });
        for index in 0..self.tabs.len() {
            let tab = self.session_tab(index, width, cx);
            // A natural-width successor inherits the closed slot until the pointer leaves.
            let slot = if self.tab_sizing.fixed_slots.is_some() {
                Some(width)
            } else if self.hold_tab_slots {
                self.tab_scroll.bounds_for_item(index).map(|b| b.size.width)
            } else {
                None
            };
            bar = bar.child(
                tab.when_some(slot, |tab, slot| tab.w(slot))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered || this.hovered_tab == Some(index) {
                            this.hovered_tab = hovered.then_some(index);
                            cx.notify();
                        }
                    }))
                    .on_aux_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if let ClickEvent::Mouse(event) = event
                            && event.down.button == MouseButton::Middle
                        {
                            this.close(index, window, cx);
                        }
                    })),
            );
        }
        bar
    }
}
