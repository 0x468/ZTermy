use gpui_kit::{
    component::{
        ActiveTheme, ElementExt, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        menu::PopupMenuItem,
        tab::{Tab, TabBar},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    CloseTab, DetachTab, DuplicateTab, FindChanged, MoveTabLeft, MoveTabRight, RenameTab, Shell,
    Workspace, profile_menu::Profile, tab_order::DraggedTab,
};

pub(super) const MAX_TAB_WIDTH: Pixels = px(320.);
const FIT_TAB_WIDTH: Pixels = px(164.);
pub(super) const TAB_STRIP_HEIGHT: Pixels = px(34.);
const MIN_TAB_WIDTH: Pixels = px(118.);
type TabCommand = fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>);

impl Workspace {
    fn tab_width(&self, strip: Pixels, window: &Window, cx: &App) -> Pixels {
        // Kit's folder tabs leave room for a curve at each end and a gap between tabs.
        let curve = cx.theme().radius_lg.min(cx.theme().font_size * (2. / 3.));
        let gap = window.rem_size() * 0.25;
        let span = strip - curve * 2. + gap;
        let slots = (span / (MIN_TAB_WIDTH + gap))
            .floor()
            .clamp(1., self.tabs.len() as f32);
        let share = (span / slots - gap).floor().min(MAX_TAB_WIDTH);
        if share < FIT_TAB_WIDTH || share >= MAX_TAB_WIDTH || slots < self.tabs.len() as f32 {
            return share;
        }

        // Only tabs narrower than their share can donate space. Use Kit's actual
        // layout so icons, numbers and font metrics are counted without shaping twice.
        let mut spare = px(0.);
        let mut recipients = self.tabs.len();
        let items = (0..self.tabs.len()).map_while(|i| self.tab_scroll.bounds_for_item(i));
        for item in items {
            // A fractional display scale can round a capped tab down by a pixel.
            let actual = item.size.width + px(1.);
            if actual < share.min(self.tab_limit) {
                spare += share - actual;
                recipients -= 1;
            }
        }
        if recipients == 0 {
            return share;
        }
        (share + (spare / recipients as f32).floor()).min(MAX_TAB_WIDTH)
    }

    pub(super) fn toolbar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tabs[self.active].current();
        let terminal = if tab.ready(cx) && self.shown_tool().is_none() {
            tab.terminal_view(cx)
        } else {
            None
        };
        if self.find_subscription.as_ref().map(|(id, _)| *id)
            != terminal.as_ref().map(Entity::entity_id)
        {
            self.find_subscription = terminal.as_ref().map(|terminal| {
                let subscription = cx.subscribe(terminal, |_, _, _: &FindChanged, cx| cx.notify());
                (terminal.entity_id(), subscription)
            });
        }
        let find = terminal
            .as_ref()
            .and_then(|terminal| terminal.update(cx, |view, cx| view.find_toolbar(cx)));
        let find_width = (window.viewport_size().width * 0.48).min(px(410.));
        let tabs = self.tab_strip(self.tab_limit, cx);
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
                        let this = owner.read(cx);
                        let resized = this.strip_width != bounds.size.width;
                        if this.hold_tab_slots && !resized {
                            return;
                        }
                        let limit = this.tab_width(bounds.size.width, window, cx);
                        if resized || this.tab_limit != limit {
                            owner.update(cx, |this, _| {
                                this.strip_width = bounds.size.width;
                                this.tab_limit = limit;
                                this.hold_tab_slots = false;
                                this.tab_scroll.scroll_to_item(this.target_tab());
                            });
                            window
                                .on_next_frame(move |_, cx| owner.update(cx, |_, cx| cx.notify()));
                        }
                    }),
            )
            .when_some(terminal, |bar, terminal| {
                if let Some(find) = find {
                    return bar.child(div().w(find_width).flex_shrink_0().child(find));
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
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.select(index, window, cx);
            if event.click_count() == 2 {
                this.edit_tab_name(index, window, cx);
            }
        }))
    }

    fn tab_strip(&self, width: Pixels, cx: &mut Context<Self>) -> TabBar {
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
            let slot = if width < FIT_TAB_WIDTH {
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
