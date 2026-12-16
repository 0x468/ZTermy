use super::{Bar, Browser, Location, dismiss_on_resize, path_label};
use crate::app::files::directory::read_error;
use gpui_kit::{
    component::{
        Disableable, IconName, Side, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    *,
};

pub(super) const ARROW: Pixels = px(20.);

impl<P: Location> Bar<'_, P> {
    pub(super) fn child_menu<V: Browser<Path = P>>(
        &self,
        parent: &P,
        index: usize,
        cx: &Context<V>,
    ) -> AnyElement {
        let caption: SharedString = format!("子目录 · {}", parent.full()).into();
        let arrow = Button::new(("file-children", index))
            .ghost()
            .xsmall()
            .w(ARROW)
            .icon(IconName::ChevronRight)
            .accessibility_label(caption.clone())
            .tooltip(caption.clone());
        if self.busy {
            return arrow.disabled(true).into_any_element();
        }
        let owner = cx.entity();
        let restore = self.restore.clone();
        let parent = parent.clone();
        let current = parent.toward(self.path);
        let cached = self.path == &parent;
        arrow
            .dropdown_menu(move |menu, window, cx| {
                dismiss_on_resize(restore.clone(), window, cx);
                let menu = menu
                    .accessibility_label(caption.clone())
                    .scrollable(true)
                    .check_side(Side::Right)
                    .min_w(px(168.));
                let target = owner.downgrade();
                let choose = move |path, window: &mut Window, cx: &mut App| {
                    let _ = target.update(cx, |files, cx| files.open_ancestor(path, window, cx));
                };
                if cached {
                    return owner.update(cx, |files, cx| {
                        folders(menu, &parent, files.directories(), None, window, cx, choose)
                    });
                }
                let read = V::read_folders(&owner, parent.clone(), cx);
                let parent = parent.clone();
                let current = current.clone();
                load(menu, window, cx, read, move |menu, names, window, cx| {
                    folders(menu, &parent, names, current.as_ref(), window, cx, choose)
                })
            })
            .into_any_element()
    }
}

fn load<N: 'static>(
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
    read: impl Future<Output = anyhow::Result<Vec<N>>> + 'static,
    fill: impl FnOnce(PopupMenu, &[N], &mut Window, &mut App) -> PopupMenu + 'static,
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

fn folders<'a, P: Location>(
    mut menu: PopupMenu,
    parent: &P,
    names: impl IntoIterator<Item = &'a P::Name>,
    current: Option<&P::Name>,
    window: &mut Window,
    cx: &mut App,
    choose: impl Fn(P, &mut Window, &mut App) + Clone + 'static,
) -> PopupMenu {
    let width = (window.viewport_size().width * 0.6).min(px(280.));
    let mut names: Vec<_> = names.into_iter().collect();
    if names.is_empty() {
        return menu.item(PopupMenuItem::new("没有子目录").disabled(true));
    }
    let item = |name: &P::Name| {
        let target = parent.child(name);
        let label: SharedString = target.label();
        let full: SharedString = target.full();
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
    names.sort_unstable_by(|a, b| P::compare_names(a, b));
    menu = menu.max_w(width);
    for group in names.chunks(GROUP) {
        let first = parent.child(group[0]).label();
        let label = if group.len() == 1 {
            first.to_string()
        } else {
            format!("{first} … {}", parent.child(group[group.len() - 1]).label())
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
                            &russh_sftp::protocol::SftpString::from("/"),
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
                load::<()>(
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
