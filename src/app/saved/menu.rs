use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    component::{
        WindowExt,
        button::ButtonVariant,
        dialog::DialogEntrance,
        input::{Input, InputState},
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
    },
    *,
};

use super::{
    Directory, HostAction,
    access::Update,
    catalog::{Row, Scope},
    sidebar::HostSidebar,
};
use crate::app::pane::Purpose;

pub(super) fn with_menu<V: HostSidebar>(
    row: Stateful<Div>,
    owner: &V,
    index: usize,
    cx: &mut Context<V>,
) -> AnyElement {
    let list = owner.list();
    let subject = match &list.catalog.rows[index] {
        Row::Group { name, .. } if name.is_empty() => return row.into_any_element(),
        Row::Group { name, .. } => Subject::Group(name.clone()),
        Row::Host(i) => Subject::Host(list.entries.clone(), *i),
    };
    let focus = list.focus.clone();
    let filter = (list.scope == Scope::Pinned).then(|| list.field.focus_handle(cx));
    let target = cx.weak_entity();
    let saved = owner.saved().clone();
    row.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |owner, _, window, cx| {
            owner.directory_active();
            let list = owner.list_mut();
            list.selected = Some(index);
            window.focus(&list.focus, cx);
            cx.notify();
        }),
    )
    .context_menu(move |menu, window, cx| {
        let menu = menu.action_context(focus.clone());
        let target = target.clone();
        match subject.clone() {
            Subject::Host(entries, i) => {
                let mut menu = menu;
                for (label, action) in [
                    ("打开 SSH", HostAction::Connect(Purpose::Terminal)),
                    ("打开 SFTP", HostAction::Connect(Purpose::Sftp)),
                    ("编辑连接", HostAction::Edit),
                ] {
                    let owner = target.clone();
                    let entries = entries.clone();
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let owner = owner.clone();
                        let entries = entries.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = owner.update(cx, |owner, cx| {
                                owner.activate_host(&entries[i], action, window, cx);
                            });
                        });
                    }));
                }
                let endpoint = entries[i].endpoint.clone();
                let pinned = saved.read(cx).access.pinned.contains(&endpoint);
                let label = if pinned { "取消置顶" } else { "置顶" };
                let groups = saved.read(cx).groups();
                let catalog = saved.clone();
                let filter = filter.clone();
                menu.separator()
                    .item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        catalog.update(cx, |saved, cx| {
                            saved.update_access(Update::Pin(endpoint.clone(), !pinned), cx)
                        });
                        if let Some(filter) = filter.clone() {
                            window.defer(cx, move |window, cx| window.focus(&filter, cx));
                        }
                    }))
                    .submenu("移动到分组", window, cx, move |menu, _, _| {
                        destinations(menu, &target, &entries, i, &groups)
                    })
            }
            Subject::Group(name) => group_menu(menu, target, name),
        }
    })
    .occlude(true)
    .into_any_element()
}

// A filtered row number can change while a menu is open. Keep its source snapshot.
#[derive(Clone)]
enum Subject {
    Host(Rc<Directory>, usize),
    Group(String),
}

impl Subject {
    fn submit<V: HostSidebar>(
        &self,
        owner: &mut V,
        field: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> bool {
        let value = field.read(cx).value();
        let name = value.trim();
        if matches!(self, Self::Group(old) if old == name) {
            return true;
        }
        let entries = &owner.saved().read(cx).entries;
        let error = match name {
            "" => Some("请输入分组名称"),
            "未分组" => Some("“未分组”是保留名称"),
            _ if entries.iter().any(|entry| entry.group == name) => Some("分组名称已存在"),
            _ => None,
        };
        if let Some(message) = error {
            crate::app::theme::warn::<Self>(message, window, cx);
            focus_name(field, window, cx);
            return false;
        }
        match self {
            Self::Host(entries, i) => owner.move_host(&entries[*i], name.to_owned(), window, cx),
            Self::Group(from) => owner.rename_group(from.clone(), name.to_owned(), window, cx),
        }
        true
    }
}

fn destinations<V: HostSidebar>(
    menu: PopupMenu,
    target: &WeakEntity<V>,
    entries: &Rc<Directory>,
    i: usize,
    groups: &[String],
) -> PopupMenu {
    let mut menu = menu.scrollable(true);
    for group in std::iter::once(String::new()).chain(groups.iter().cloned()) {
        let label = if group.is_empty() {
            "未分组"
        } else {
            &group
        };
        let current = group == entries[i].group;
        let target = target.clone();
        let entries = entries.clone();
        menu = menu.item(
            PopupMenuItem::new(label.to_owned())
                .checked(current)
                .disabled(current)
                .on_click(move |_, window, cx| {
                    let _ = target.update(cx, |owner, cx| {
                        owner.move_host(&entries[i], group.clone(), window, cx);
                    });
                }),
        );
    }
    let target = target.clone();
    let subject = Subject::Host(entries.clone(), i);
    menu.separator().item(
        PopupMenuItem::new("新建分组…").on_click(move |_, window, cx| {
            ask_name(target.clone(), subject.clone(), window, cx);
        }),
    )
}

fn group_menu<V: HostSidebar>(menu: PopupMenu, target: WeakEntity<V>, name: String) -> PopupMenu {
    let owner = target.clone();
    let subject = Subject::Group(name.clone());
    menu.item(
        PopupMenuItem::new("重命名分组").on_click(move |_, window, cx| {
            ask_name(owner.clone(), subject.clone(), window, cx);
        }),
    )
    .item(
        PopupMenuItem::new("解散分组")
            .danger()
            .on_click(move |_, window, cx| {
                dissolve(target.clone(), name.clone(), window, cx);
            }),
    )
}

fn ask_name<V: HostSidebar>(
    target: WeakEntity<V>,
    subject: Subject,
    window: &mut Window,
    cx: &mut App,
) {
    window.defer(cx, move |window, cx| {
        let (title, action, value) = match &subject {
            Subject::Host(..) => ("新建分组", "移动", String::new()),
            Subject::Group(name) => ("重命名分组", "保存", name.clone()),
        };
        let field = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let first = Cell::new(true);
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                focus_name(&field, window, cx);
            }
            let target = target.clone();
            let subject = subject.clone();
            let field = field.clone();
            dialog
                .confirm()
                .centered()
                .width(px(360.))
                .entrance(DialogEntrance::FadeSlide)
                .title(title)
                .child(Input::new(&field).aria_label("分组名称"))
                .cancel_text("取消")
                .ok_text(action)
                .on_ok(move |_, window, cx| {
                    target
                        .update(cx, |owner, cx| subject.submit(owner, &field, window, cx))
                        .unwrap_or(true)
                })
        });
    });
}

fn focus_name(field: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    field.update(cx, |field, cx| {
        field.focus(window, cx);
        field.select_all(window, cx);
    });
}

fn dissolve<V: HostSidebar>(
    target: WeakEntity<V>,
    name: String,
    window: &mut Window,
    cx: &mut App,
) {
    window.defer(cx, move |window, cx| {
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let target = target.clone();
            let name = name.clone();
            dialog
                .confirm()
                .centered()
                .width(px(360.))
                .entrance(DialogEntrance::FadeSlide)
                .title("解散分组")
                .description(format!("「{name}」中的主机将移至未分组。"))
                .cancel_text("取消")
                .ok_text("解散")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = target.update(cx, |owner, cx| {
                        owner.rename_group(name.clone(), String::new(), window, cx);
                    });
                    true
                })
        });
    });
}
