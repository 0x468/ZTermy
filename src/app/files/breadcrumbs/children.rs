use gpui_kit::{
    component::{
        Disableable, IconName, Side, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    *,
};
use russh_sftp::protocol::SftpString;

use super::{Files, dismiss_on_resize, display_bytes, display_path, path_label};
use crate::app::files::directory::{child_toward, read_error};

pub(super) const ARROW: Pixels = px(20.);

impl Files {
    pub(super) fn child_menu(&self, parent: &[u8], cx: &Context<Self>) -> AnyElement {
        let caption: SharedString = format!("子目录 · {}", display_bytes(parent)).into();
        let arrow = Button::new(("remote-children", parent.len()))
            .ghost()
            .xsmall()
            .w(ARROW)
            .icon(IconName::ChevronRight)
            .accessibility_label(caption.clone())
            .tooltip(caption.clone());
        if self.busy() || self.sftp.is_none() {
            return arrow.disabled(true).into_any_element();
        }
        let owner = cx.entity();
        let parent = SftpString::from(parent);
        arrow
            .dropdown_menu(move |menu, window, cx| {
                dismiss_on_resize(owner.read(cx).breadcrumb_focus(), window, cx);
                let files = owner.read(cx);
                let menu = menu
                    .accessibility_label(caption.clone())
                    .scrollable(true)
                    .check_side(Side::Right)
                    .min_w(px(168.));
                let target = owner.downgrade();
                let choose = move |path: SftpString, window: &mut Window, cx: &mut App| {
                    let _ = target.update(cx, |files, cx| files.open_ancestor(path, window, cx));
                };
                if files.path == parent {
                    return owner.update(cx, |files, cx| {
                        // All sort orders keep directories first, independent of the filter.
                        let names = files
                            .entries
                            .iter()
                            .take_while(|entry| entry.kind.is_dir())
                            .map(|entry| &entry.name);
                        folders(menu, &parent, names, None, window, cx, choose)
                    });
                }

                let current =
                    child_toward(parent.as_bytes(), files.path.as_bytes()).map(SftpString::from);
                let session = files.sftp.clone().unwrap();
                let path = parent.clone();
                let job = files.runtime.spawn(async move {
                    let mut names: Vec<_> = session
                        .read_dir(path)
                        .await?
                        .filter(|entry| entry.file_type().is_dir())
                        .map(|entry| entry.file_name())
                        .collect();
                    names.sort_unstable();
                    Ok::<_, anyhow::Error>(names)
                });
                let read = job.abort_handle();
                cx.on_release(move |_, _| read.abort()).detach();
                let parent = parent.clone();
                load(
                    menu,
                    window,
                    cx,
                    async { job.await? },
                    move |menu, names, window, cx| {
                        folders(menu, &parent, names, current.as_ref(), window, cx, choose)
                    },
                )
            })
            .into_any_element()
    }
}

fn load(
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
    read: impl Future<Output = anyhow::Result<Vec<SftpString>>> + 'static,
    fill: impl FnOnce(PopupMenu, &[SftpString], &mut Window, &mut App) -> PopupMenu + 'static,
) -> PopupMenu {
    let wait = cx.spawn_in(window, async move |menu, cx| {
        let result = read.await;
        let _ = menu.update_in(cx, |menu, window, cx| {
            menu.rebuild(window, cx, |menu, window, cx| match result {
                Ok(names) => fill(menu, &names, window, cx),
                Err(error) => {
                    menu.item(PopupMenuItem::new(read_error(&error, false)).disabled(true))
                }
            });
        });
    });
    cx.on_release(move |_, _| drop(wait)).detach();
    menu.item(PopupMenuItem::new("正在读取…").disabled(true))
}

fn folders<'a>(
    mut menu: PopupMenu,
    parent: &SftpString,
    names: impl IntoIterator<Item = &'a SftpString>,
    current: Option<&SftpString>,
    window: &mut Window,
    cx: &mut App,
    choose: impl Fn(SftpString, &mut Window, &mut App) + Clone + 'static,
) -> PopupMenu {
    let width = (window.viewport_size().width * 0.6).min(px(280.));
    let mut names: Vec<_> = names.into_iter().collect();
    if names.is_empty() {
        return menu.item(PopupMenuItem::new("没有子目录").disabled(true));
    }
    let item = |name: &SftpString| {
        let target = parent.join(name);
        let label: SharedString = display_path(name).into_owned().into();
        let full: SharedString = display_path(&target).into_owned().into();
        let path = full.clone();
        let choose = choose.clone();
        PopupMenuItem::element(move |_, _| path_label(label.clone(), path.clone()).max_w(width))
            .icon(IconName::Folder)
            .checked(current == Some(name))
            .accessibility_label(full)
            .on_click(move |_, window, cx| choose(target.clone(), window, cx))
    };
    // Kit lays out every item in a scrollable menu. Submenus only lay out
    // their own children when the user opens that range.
    const GROUP: usize = 40;
    if names.len() <= 2 * GROUP {
        return names
            .into_iter()
            .fold(menu, |menu, name| menu.item(item(name)));
    }
    names.sort_unstable();
    menu = menu.max_w(width);
    for group in names.chunks(GROUP) {
        let first = display_path(group[0]);
        let label = if group.len() == 1 {
            first.into_owned()
        } else {
            format!("{first} … {}", display_path(group[group.len() - 1]))
        };
        let child = PopupMenu::build(window, cx, |child, _, _| {
            let child = child
                .min_w(px(168.))
                .scrollable(true)
                .check_side(Side::Right);
            group
                .iter()
                .fold(child, |child, name| child.item(item(name)))
        });
        let mut range = PopupMenuItem::submenu(label, child);
        if current.is_some_and(|name| group.contains(&name)) {
            range = range.icon(IconName::Check);
        }
        menu = menu.item(range);
    }
    menu
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use gpui_kit::{Focusable, TestAppContext, base::Root, test::TestWindowExt};
    use tokio::sync::oneshot;

    use super::{PopupMenu, folders, load};
    use crate::app::theme;

    #[gpui_kit::test]
    fn async_branch_keeps_keyboard_focus_and_chooses_the_original_bytes(cx: &mut TestAppContext) {
        cx.update(theme::init);
        let selected = Rc::new(RefCell::new(None));
        let (send, read) = oneshot::channel();
        let (_, ui) = cx.add_window_view(|window, cx| {
            let selected = selected.clone();
            let menu = PopupMenu::build(window, cx, |menu, window, cx| {
                load(
                    menu,
                    window,
                    cx,
                    async { Ok(read.await?) },
                    move |menu, names, window, cx| {
                        folders(
                            menu,
                            &"/".into(),
                            names,
                            Some(&names[0]),
                            window,
                            cx,
                            move |path, _, _| {
                                selected.replace(Some(path));
                            },
                        )
                    },
                )
            });
            window.focus(&menu.focus_handle(cx), cx);
            Root::new(menu, window, cx)
        });
        ui.update(|window, cx| window.render_frame(cx));
        send.send(vec![
            b"a-\xfe".as_slice().into(),
            b"a-\xff".as_slice().into(),
        ])
        .unwrap();
        ui.run_until_parked();
        ui.update(|window, cx| window.render_frame(cx));
        ui.simulate_keystrokes("down down enter");
        assert_eq!(selected.take().unwrap().as_bytes(), b"/a-\xff");
    }

    #[gpui_kit::test]
    fn dismissing_before_the_reply_releases_the_menu_waiter(cx: &mut TestAppContext) {
        cx.update(theme::init);
        let (send, read) = oneshot::channel();
        let ui = cx.add_empty_window();
        let menu = ui.update(|window, cx| {
            PopupMenu::build(window, cx, |menu, window, cx| {
                load(
                    menu,
                    window,
                    cx,
                    async { Ok(read.await?) },
                    |menu, _, _, _| menu,
                )
            })
        });
        ui.run_until_parked();
        assert!(!send.is_closed());
        ui.update(|_, _| drop(menu));
        ui.run_until_parked();
        assert!(send.is_closed());
    }
}
