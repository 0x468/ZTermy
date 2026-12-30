use super::super::menu::Subject;
use super::*;

impl Local {
    fn summary(&self, info: &SessionInfo) -> String {
        let open = info
            .views
            .iter()
            .filter(|view| {
                view.panes
                    .iter()
                    .any(|pane| self.visible.contains(&pane.id))
            })
            .count();
        format!(
            "{} · {open}/{} 个窗口 · {}/{} 个窗格",
            if self.active.is_some() {
                "当前"
            } else {
                "本机"
            },
            info.windows,
            self.visible.len(),
            info.panes
        )
    }
}

impl Manager {
    fn detached(&self, key: Identity) -> Option<&SessionInfo> {
        self.rows
            .iter()
            .map(|row| &row.info)
            .find(|info| info.identity() == key && info.attached == 0)
    }

    fn restore_button(&self, info: &SessionInfo, cx: &Context<Self>) -> Button {
        let session = info.id;
        Button::new(("mux-restore", session as usize))
            .small()
            .ghost()
            .label("恢复其余")
            .accessibility_label(format!("恢复其余 {}", info.name))
            .disabled(!self.ready())
            .on_click(cx.listener(move |manager, _, _, cx| {
                manager.send(
                    Operation::Visit {
                        session,
                        target: Selection::All,
                        destination: Destination::Here,
                    },
                    cx,
                );
            }))
    }

    pub(super) fn row(&self, row: &Row, open: bool, cx: &Context<Self>) -> Div {
        let info = &row.info;
        let key = info.identity();
        let name = &info.name;
        let id = info.id as usize;
        let detached = info.attached == 0;
        let current = row
            .local
            .as_ref()
            .is_some_and(|local| local.active.is_some());
        let writable = row.writable();
        let details = match &row.local {
            Some(local) if writable => local.summary(info),
            _ => {
                let status = if detached { "已分离" } else { "使用中" };
                format!("{status} · {} 个窗口 · {} 个窗格", info.windows, info.panes)
            }
        };
        let muted = cx.theme().muted_foreground;
        let labels = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Label::new(name.to_string())
                            .min_w_0()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .text_ellipsis_middle()
                            .when(current, |text| text.text_color(cx.theme().primary)),
                    )
                    .child(
                        Label::new(info.multiplexer.clone())
                            .flex_none()
                            .text_xs()
                            .text_color(muted),
                    ),
            )
            .child(Label::new(details).text_xs().text_color(muted).truncate());
        let header = div().flex_1().min_w_0().flex().items_center();
        let header = if info.views.is_empty() {
            header.px_2().child(labels)
        } else {
            let (toggle, icon) = if open {
                ("折叠", IconName::ChevronDown)
            } else {
                ("展开", IconName::ChevronRight)
            };
            header.child(
                Button::new(("mux-toggle", id))
                    .ghost()
                    .small()
                    .flex_1()
                    .min_w_0()
                    .h(px(46.))
                    .track_focus(&row.header)
                    .aria_expanded(open)
                    .icon(icon)
                    .child(labels)
                    .accessibility_label(format!("{toggle} {name}"))
                    .tooltip(name.to_string())
                    .on_click(cx.listener(move |manager, _, _, cx| {
                        let searching = !manager.field.read(cx).value().is_empty();
                        let row = manager
                            .rows
                            .iter_mut()
                            .find(|r| r.info.identity() == key)
                            .unwrap();
                        if searching {
                            row.search_open = Some(!open);
                        } else {
                            row.expanded = !open;
                        }
                        cx.notify();
                    })),
            )
        };
        let subject = Subject::new(info, Selection::All);
        let body = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(56.))
            .px_2()
            .gap_1();
        if !writable {
            return body
                .child(header)
                .child(
                    Label::new(format!("{} 个客户端", info.attached))
                        .text_xs()
                        .text_color(muted),
                )
                .when(row.local.is_none(), |body| {
                    body.child(
                        Button::new(("mux-takeover", id))
                            .small()
                            .track_focus(&row.primary)
                            .label("接管")
                            .accessibility_label(format!("接管 {name}"))
                            .loading(matches!(self.state, State::TakingOver(target) if target == info.id))
                            .disabled(!self.ready())
                            .on_click(cx.listener(move |manager, _, window, cx| {
                                manager.takeover(key, window, cx);
                            })),
                    )
                });
        }
        let body = body.child(subject.context(header, cx)).when(
            row.local
                .as_ref()
                .is_some_and(|local| local.visible.len() < info.panes),
            |body| body.child(self.restore_button(info, cx)),
        );
        let label = if detached { "接回" } else { "分离" };
        let primary = Button::new(("mux-open", id))
            .small()
            .when(detached, |button| button.primary())
            .track_focus(&row.primary)
            .label(label)
            .accessibility_label(format!("{label} {name}"))
            .disabled(!self.ready())
            .on_click(cx.listener(move |manager, _, _, cx| {
                if !detached {
                    manager.send(
                        Operation::Hide {
                            session: key.session,
                            target: Selection::All,
                        },
                        cx,
                    );
                } else if let Some(info) = manager.detached(key) {
                    manager.send(Operation::Open(Request::Attach(info.clone())), cx);
                }
            }));
        body.child(primary)
            .when(detached, |body| {
                body.child(
                    Button::new(("mux-end", id))
                        .small()
                        .ghost()
                        .track_focus(&row.end)
                        .icon(IconName::CircleStop)
                        .accessibility_label(format!("结束 {name}"))
                        .tooltip(format!("结束 {name}"))
                        .loading(matches!(self.state, State::Ending(target) if target == info.id))
                        .disabled(!self.ready())
                        .on_click(cx.listener(move |manager, _, window, cx| {
                            if let Some(info) = manager.detached(key) {
                                manager.confirm_end(info, Selection::All, window, cx);
                            }
                        })),
                )
            })
            .when(self.ready(), |body| {
                body.child(subject.button(format!("管理会话 {name}"), cx))
            })
    }
}
