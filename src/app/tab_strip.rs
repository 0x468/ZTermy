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
    CloseTab, DuplicateTab, FindChanged, MoveTabLeft, MoveTabRight, RenameTab, Shell, Workspace,
    profile_menu::Profile, tab_order::DraggedTab,
};

pub(super) const MAX_TAB_WIDTH: Pixels = px(210.);
const MIN_TAB_WIDTH: Pixels = px(118.);
type TabCommand = fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>);

impl Workspace {
    fn tab_width(&self, window: &Window, cx: &App) -> Pixels {
        // Kit's folder tabs leave room for a curve at each end and a gap between tabs.
        let curve = cx.theme().radius_lg.min(cx.theme().font_size * (2. / 3.));
        let gap = window.rem_size() * 0.25;
        let span = self.strip_width - curve * 2. + gap;
        let slots = (span / (MIN_TAB_WIDTH + gap))
            .floor()
            .clamp(1., self.tabs.len() as f32);
        (span / slots - gap).floor().min(MAX_TAB_WIDTH)
    }

    pub(super) fn toolbar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tabs[self.active].current();
        let terminal = if tab.ready(cx) && (!super::Pane::narrow(window) || self.tools().empty()) {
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
        // Keep the session strip usable before spending space on dock shortcuts.
        let width_for_tabs = window.viewport_size().width
            - px(272.)
            - if find.is_some() { find_width } else { px(0.) };
        let show_docks = window.viewport_size().width >= px(900.)
            && width_for_tabs
                >= (MIN_TAB_WIDTH + window.rem_size() * 0.25) * self.tabs.len() as f32;
        let width = self
            .held_tab_width
            .unwrap_or_else(|| self.tab_width(window, cx));
        let tabs = self.tab_strip(width, cx);
        let measured = self.strip_width;
        let owner = cx.entity();
        div()
            .flex()
            .items_center()
            .h(px(42.))
            .bg(cx.theme().tokens.tab_bar)
            .gap_1()
            .px_2()
            .when(self.tabs.len() > 1, |bar| {
                bar.child(Self::switch_button(cx))
            })
            .child(
                div()
                    .id("session-strip")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_end()
                    .child(Self::wheel_switch(cx))
                    .child(tabs)
                    .on_drop(cx.listener(Self::drop_tab))
                    .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                        if !inside && this.held_tab_width.take().is_some() {
                            this.tab_scroll.scroll_to_item(this.target_tab());
                            cx.notify();
                        }
                    }))
                    .on_prepaint(move |bounds, _, cx| {
                        if measured != bounds.size.width {
                            owner.update(cx, |this, cx| {
                                this.strip_width = bounds.size.width;
                                this.held_tab_width = None;
                                this.tab_scroll.scroll_to_item(this.target_tab());
                                cx.notify();
                            });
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
            .when(self.tabs[self.active].current().ready(cx), |bar| {
                bar.child(self.layout_controls(show_docks, cx))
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

    fn close_button(
        &self,
        index: usize,
        title: &str,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> Button {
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
                this.held_tab_width = (width < MAX_TAB_WIDTH
                    && index + 1 < this.tabs.len()
                    && matches!(event, ClickEvent::Mouse(_)))
                .then_some(width);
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
            Profile::Local(shell) if width < px(164.) && session.custom_name.is_none() => {
                match shell {
                    Shell::PowerShell => "PS".into(),
                    Shell::Cmd => "CMD".into(),
                }
            }
            _ => label,
        };
        let caption = div()
            .flex()
            .flex_auto()
            .min_w_0()
            .items_center()
            .child(div().flex_shrink_0().mr_1p5().child(icon))
            .child(div().min_w_0().truncate().child(label))
            .when_some(session.number(), |row, number| {
                row.child(div().flex_shrink_0().ml_1().child(format!("· {number}")))
            });
        let tab = Tab::new().child(caption);
        let tab = if index == self.active || self.hovered_tab == Some(index) {
            tab.suffix(self.close_button(index, &title, width, cx))
        } else if width < MAX_TAB_WIDTH {
            tab
        } else {
            // Natural-width tabs need a placeholder so hovering doesn't move neighbors.
            tab.suffix(div().size_5())
        };
        tab.when(self.tabs.len() > 1, |tab| {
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
        let fitted = width < MAX_TAB_WIDTH;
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
                .separator()
                .item(item("关闭标签页", Box::new(CloseTab), Self::close))
            });
        for index in 0..self.tabs.len() {
            let tab = self.session_tab(index, width, cx);
            bar = bar.child(
                tab.when(fitted, |tab| tab.w(width))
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
