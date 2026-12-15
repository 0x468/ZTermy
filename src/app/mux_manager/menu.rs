use gpui_kit::{
    assets::IconName,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    },
};

use super::*;

#[derive(Clone, Copy)]
pub(super) struct Subject {
    key: Identity,
    target: Selection,
}

#[derive(Clone, Copy)]
enum Intent {
    Visit(Selection, Destination),
    Hide,
    Rename(Option<u32>),
    End,
    NewWindow,
    Split(u32, bool),
}

impl Subject {
    pub(super) fn new(info: &SessionInfo, target: Selection) -> Self {
        Self {
            key: info.identity(),
            target,
        }
    }

    fn id(self) -> (&'static str, usize) {
        match self.target {
            Selection::All => ("mux-session-more", self.key.session as usize),
            Selection::Window(id, _) => ("mux-window-more", id as usize),
            Selection::Pane(id) => ("mux-pane-more", id as usize),
        }
    }

    pub(super) fn button(self, label: String, cx: &Context<Manager>) -> impl IntoElement + use<> {
        let panel = cx.weak_entity();
        Button::new(self.id())
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .accessibility_label(label.clone())
            .tooltip(label)
            .dropdown_menu(move |menu, _, cx| self.menu(menu, &panel, cx))
    }

    pub(super) fn context(self, area: Div, cx: &Context<Manager>) -> AnyElement {
        let panel = cx.weak_entity();
        area.id(format!("context-{}-{}", self.id().0, self.id().1))
            .context_menu(move |menu, _, cx| self.menu(menu, &panel, cx))
            .occlude(true)
            .into_any_element()
    }

    fn menu(self, mut menu: PopupMenu, panel: &WeakEntity<Manager>, cx: &App) -> PopupMenu {
        let Some(manager) = panel.upgrade() else {
            return menu;
        };
        let Some(row) = self.resolve(manager.read(cx)) else {
            return menu;
        };
        let info = &row.info;
        let item = |label: &'static str, intent: Intent| {
            let panel = panel.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let panel = panel.clone();
                window.defer(cx, move |window, cx| {
                    let _ =
                        panel.update(cx, |manager, cx| self.perform(manager, intent, window, cx));
                });
            })
        };
        let visit = |label, where_to| item(label, Intent::Visit(self.target, where_to));
        let visible = |pane: &u32| row.local.as_ref().is_some_and(|l| l.visible.contains(pane));
        match self.target {
            Selection::All => {
                if let Some(local) = &row.local {
                    if local.visible.len() < info.panes {
                        menu = menu.item(visit("恢复其余窗口和窗格", Destination::Here));
                    }
                    menu = menu.item(item("分离会话", Intent::Hide));
                } else {
                    menu = menu.item(visit("接回全部窗口", Destination::Here));
                }
                menu = menu
                    .separator()
                    .item(item("新建远端窗口", Intent::NewWindow))
                    .item(item("重命名会话", Intent::Rename(None)));
                if info.attached == 0 {
                    menu = menu
                        .separator()
                        .item(item("结束远端会话", Intent::End).danger());
                }
                menu
            }
            Selection::Window(id, focus) => {
                let open = visible(&focus);
                menu = menu
                    .item(visit(
                        if open {
                            "切换到窗口"
                        } else {
                            "打开窗口"
                        },
                        Destination::Here,
                    ))
                    .item(visit("在独立标签页打开", Destination::Tab))
                    .item(visit("在新程序窗口打开", Destination::Window));
                if open {
                    menu = menu.item(item("隐藏窗口", Intent::Hide));
                }
                menu.separator()
                    .item(item("重命名窗口", Intent::Rename(Some(id))))
                    .separator()
                    .item(item("结束远端窗口", Intent::End).danger())
            }
            Selection::Pane(id) => {
                let view = info
                    .views
                    .iter()
                    .find(|view| view.panes.iter().any(|pane| pane.id == id))
                    .unwrap();
                let open = visible(&id);
                menu = menu
                    .item(item(
                        if open {
                            "切换到窗格"
                        } else {
                            "打开所在窗口"
                        },
                        Intent::Visit(Selection::Window(view.id, id), Destination::Here),
                    ))
                    .item(visit("在独立标签页打开窗格", Destination::Tab))
                    .item(visit("在新程序窗口打开窗格", Destination::Window));
                if open {
                    menu = menu.item(item("隐藏窗格", Intent::Hide));
                }
                menu.separator()
                    .item(item("向右拆分窗格", Intent::Split(id, true)))
                    .item(item("向下拆分窗格", Intent::Split(id, false)))
                    .separator()
                    .item(item("结束远端窗格", Intent::End).danger())
            }
        }
    }

    fn resolve(self, manager: &Manager) -> Option<&Row> {
        manager
            .rows
            .iter()
            .find(|row| manager.ready() && row.info.identity() == self.key && row.writable())
    }

    fn perform(
        self,
        manager: &mut Manager,
        intent: Intent,
        window: &mut Window,
        cx: &mut Context<Manager>,
    ) {
        let Some(row) = self.resolve(manager) else {
            return;
        };
        let info = &row.info;
        let session = info.id;
        let op = match intent {
            Intent::Visit(Selection::All, _) if info.attached == 0 => {
                Operation::Open(Request::Attach(info.clone()))
            }
            Intent::Visit(target, destination) => Operation::Visit {
                session,
                target,
                destination,
            },
            Intent::Hide => Operation::Hide {
                session,
                target: self.target,
            },
            Intent::NewWindow => Operation::Change(info.clone(), Change::NewWindow),
            Intent::Split(id, right) => Operation::Change(info.clone(), Change::Split(id, right)),
            Intent::End => return manager.confirm_end(info, self.target, window, cx),
            Intent::Rename(id) => return manager.rename(info, id, window, cx),
        };
        manager.send(op, cx);
    }
}
