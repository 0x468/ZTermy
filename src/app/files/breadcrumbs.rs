mod children;

use std::collections::HashSet;

use gpui_kit::{
    component::{
        ActiveTheme, Disableable, ElementExt, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};
use russh_sftp::protocol::SftpString;

use super::{
    Files,
    directory::{Target, display_bytes, display_path},
};
use crate::app::{dialog::dismiss_on_resize, theme::text_tooltip};

// Each destination is a prefix of the server's canonical path. Display text may be lossy.
fn ancestors(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    path.iter()
        .enumerate()
        .rev()
        .filter(move |&(i, b)| *b == b'/' && i + 1 < path.len())
        .map(|(i, _)| &path[..i.max(1)])
}

fn folder_name(path: &[u8]) -> SharedString {
    let leaf = path.rsplit(|&b| b == b'/').find(|part| !part.is_empty());
    display_bytes(leaf.unwrap_or(b"/")).into_owned().into()
}

fn path_label(label: SharedString, full: SharedString) -> Stateful<Div> {
    div()
        .id("path-label")
        .min_w_0()
        .truncate()
        .text_ellipsis_middle()
        .child(label)
        .tooltip(text_tooltip(full))
}

impl Files {
    fn open_ancestor(&mut self, path: SftpString, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.navigation.panel, cx);
        self.open_target(Target::Directory(path), window, cx);
    }

    fn ancestor_menu(&self, cx: &Context<Self>) -> AnyElement {
        let button = Button::new("remote-ancestors")
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .tooltip("上级目录列表");
        if self.busy() {
            return button.disabled(true).into_any_element();
        }
        let owner = cx.weak_entity();
        let path = self.path.clone();
        let restore = self.breadcrumb_focus();
        button
            .dropdown_menu(move |menu, window, cx| {
                dismiss_on_resize(restore.clone(), window, cx);
                let width = (window.viewport_size().width * 0.6).min(px(280.));
                let mut menu = menu
                    .accessibility_label("上级目录列表")
                    .scrollable(true)
                    .min_w(px(168.));
                let mut seen = HashSet::new();
                for (index, target) in ancestors(path.as_bytes()).enumerate() {
                    let owner = owner.clone();
                    let label = folder_name(target);
                    let distance = (!seen.insert(label.clone())).then(|| format!("↑{}", index + 1));
                    let path: SharedString = display_bytes(target).into_owned().into();
                    let full = path.clone();
                    let target = SftpString::from(target);
                    menu = menu.item(
                        PopupMenuItem::element(move |_, cx| {
                            div()
                                .flex()
                                .flex_1()
                                .items_center()
                                .gap_2()
                                .child(path_label(label.clone(), full.clone()).max_w(width))
                                .when_some(distance.clone(), |row, levels| {
                                    row.justify_between().child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(levels),
                                    )
                                })
                        })
                        .icon(IconName::Folder)
                        .accessibility_label(path)
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |files, cx| {
                                files.open_ancestor(target.clone(), window, cx);
                            });
                        }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    fn breadcrumb_focus(&self) -> FocusHandle {
        if self.selected_row().is_some() {
            self.navigation.row.clone()
        } else {
            self.navigation.location.clone()
        }
    }

    pub(super) fn breadcrumbs(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let width = self.navigation.address_width;
        let owner = cx.entity();
        let mut row = div()
            .id("remote-breadcrumbs")
            .role(Role::Navigation)
            .aria_label(format!("远端目录 · {}", display_path(&self.path)))
            .flex()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .on_prepaint(move |bounds, window, cx| {
                if bounds.size.width != width {
                    owner.update(cx, |files, _| {
                        files.navigation.address_width = bounds.size.width
                    });
                    window.on_next_frame(move |_, cx| {
                        owner.update(cx, |_, cx| cx.notify());
                    });
                }
            });
        let path = self.path.as_bytes();
        let current = folder_name(path);
        let rem = window.rem_size();
        let measure = |label: &SharedString| {
            let run = window.text_style().to_run(label.len());
            window
                .text_system()
                .shape_line(label.clone(), rem * 0.875, &[run], None)
                .width
        };
        // The address shares its row with the Shell actions. Budget for both
        // directory menus even when the parent's name moves under the ellipsis.
        let arrow = children::ARROW;
        let ellipsis = rem * 1.5;
        let padding = rem * 0.5 + px(2.);
        let leaf = measure(&current).ceil() + padding;
        let preferred = leaf.min(width * 0.5);
        let mut remaining = width - arrow;
        let mut visible = Vec::new();
        for target in ancestors(path) {
            let label = folder_name(target);
            let natural = measure(&label).ceil() + padding;
            let overflow = if target == b"/" { px(0.) } else { ellipsis };
            let room = remaining - arrow - overflow;
            let slot = if visible.is_empty() {
                let minimum = natural.min(rem * 2.5 + padding);
                if room < minimum + leaf.min(rem * 4.) {
                    row = row
                        .child(self.ancestor_menu(cx))
                        .child(self.child_menu(target, cx));
                    remaining -= ellipsis + arrow;
                    break;
                }
                natural.min((room - preferred).max(minimum))
            } else if natural + preferred <= room {
                natural
            } else {
                row = row.child(self.ancestor_menu(cx));
                remaining -= ellipsis;
                break;
            };
            remaining -= slot + arrow;
            visible.push((target, label, slot));
        }
        for (target, label, slot) in visible.into_iter().rev() {
            let full = display_bytes(target);
            let button = Button::new(("remote-ancestor", target.len()))
                .small()
                .ghost()
                .px_1()
                .w(slot)
                .flex_shrink_0()
                .accessibility_label(format!("转到 {full}"))
                .disabled(self.busy())
                .child(
                    path_label(label, full.into_owned().into())
                        .text_color(cx.theme().muted_foreground),
                );
            let arrow = self.child_menu(target, cx);
            let target = SftpString::from(target);
            row = row
                .child(button.on_click(cx.listener(move |files, _, window, cx| {
                    files.open_ancestor(target.clone(), window, cx);
                })))
                .child(arrow);
        }
        row.child(
            Button::new("remote-location")
                .small()
                .ghost()
                .px_1()
                .flex_1()
                .min_w_0()
                .track_focus(&self.navigation.location)
                .accessibility_label("编辑远端路径")
                .disabled(!self.can_edit_address())
                .child(
                    path_label(
                        current,
                        format!("{} · Ctrl+L", display_path(&self.path)).into(),
                    )
                    .when(self.name_edit.is_some(), |label| {
                        label.text_color(cx.theme().foreground)
                    })
                    .flex_1(),
                )
                .when(remaining >= leaf + rem, |button| {
                    button.child(
                        Icon::new(gpui_kit::assets::IconName::Pencil)
                            .xsmall()
                            .text_color(cx.theme().muted_foreground),
                    )
                })
                .on_click(cx.listener(|files, _, window, cx| files.edit_address(window, cx))),
        )
        .child(self.child_menu(path, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::ancestors;
    use crate::app::files::directory::child_toward;

    #[test]
    fn jumping_across_repeated_names_preserves_the_original_directory_bytes() {
        let path = b"/logs/\xff/logs/daily";
        let targets: Vec<_> = ancestors(path).collect();
        assert_eq!(
            targets,
            [b"/logs/\xff/logs".as_slice(), b"/logs/\xff", b"/logs", b"/"]
        );
        assert_eq!(child_toward(targets[2], path), Some(b"\xff".as_slice()));
        assert_eq!(child_toward(b"/", path), Some(b"logs".as_slice()));
        assert_eq!(child_toward(b"/log", path), None);
        assert_eq!(ancestors(b"/").next(), None);
    }
}
