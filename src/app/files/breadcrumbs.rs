mod children;
mod remote;

use std::collections::HashSet;

use crate::app::{dialog::dismiss_on_resize, theme::text_tooltip};
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, ElementExt, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};

// Only labels are text. Menu actions retain the server bytes or Windows path.
pub(super) trait Location: Clone + Eq + 'static {
    type Name: Clone + Eq + 'static;

    fn compare_names(a: &Self::Name, b: &Self::Name) -> std::cmp::Ordering;
    fn parents(&self) -> impl Iterator<Item = Self>;
    fn child(&self, name: &Self::Name) -> Self;
    fn toward(&self, descendant: &Self) -> Option<Self::Name>;
    fn label(&self) -> SharedString;
    fn full(&self) -> SharedString;
}

pub(super) struct Bar<'a, P> {
    pub path: &'a P,
    pub width: Pixels,
    pub focus: &'a FocusHandle,
    pub restore: &'a FocusHandle,
    pub busy: bool,
    pub editable: bool,
    pub edit_label: SharedString,
    pub description: SharedString,
}

pub(super) trait Browser: Sized + 'static {
    type Path: Location;

    fn set_width(&mut self, width: Pixels);
    fn open_ancestor(&mut self, path: Self::Path, window: &mut Window, cx: &mut Context<Self>);
    fn edit_path(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn directories(&self) -> impl Iterator<Item = &<Self::Path as Location>::Name>;
    fn read_folders(
        owner: &Entity<Self>,
        parent: Self::Path,
        cx: &mut Context<PopupMenu>,
    ) -> impl Future<Output = anyhow::Result<Vec<<Self::Path as Location>::Name>>> + 'static;
}

fn path_label(label: SharedString, full: SharedString) -> Stateful<Div> {
    div()
        .id("path-label")
        .min_w_0()
        .whitespace_nowrap()
        .text_ellipsis_middle()
        .child(label)
        .tooltip(text_tooltip(full))
}

impl<P: Location> Bar<'_, P> {
    fn ancestor_menu<V: Browser<Path = P>>(&self, cx: &Context<V>) -> AnyElement {
        let button = Button::new("file-ancestors")
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .tooltip("上级目录列表");
        if self.busy {
            return button.disabled(true).into_any_element();
        }
        let owner = cx.weak_entity();
        let path = self.path.clone();
        let restore = self.restore.clone();
        button
            .dropdown_menu(move |menu, window, cx| {
                dismiss_on_resize(restore.clone(), window, cx);
                let width = (window.viewport_size().width * 0.6).min(px(280.));
                let mut menu = menu
                    .accessibility_label("上级目录列表")
                    .scrollable(true)
                    .min_w(px(168.));
                let mut seen = HashSet::new();
                for (index, target) in path.parents().enumerate() {
                    let owner = owner.clone();
                    let label = target.label();
                    let distance = (!seen.insert(label.clone())).then(|| format!("↑{}", index + 1));
                    let path: SharedString = target.full();
                    let full = path.clone();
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

    pub(super) fn render<V: Browser<Path = P>>(
        &self,
        window: &Window,
        cx: &mut Context<V>,
    ) -> Stateful<Div> {
        let width = self.width;
        let owner = cx.entity();
        let mut row = div()
            .id("file-breadcrumbs")
            .role(Role::Navigation)
            .aria_label(self.description.clone())
            .flex()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .on_prepaint(move |bounds, window, cx| {
                if bounds.size.width != width {
                    owner.update(cx, |files, _| files.set_width(bounds.size.width));
                    window.on_next_frame(move |_, cx| {
                        owner.update(cx, |_, cx| cx.notify());
                    });
                }
            });
        let current = self.path.label();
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
        let mut parents = self.path.parents().peekable();
        while let Some(target) = parents.next() {
            let label = target.label();
            let natural = measure(&label).ceil() + padding;
            let overflow = if parents.peek().is_none() {
                px(0.)
            } else {
                ellipsis
            };
            let room = remaining - arrow - overflow;
            let slot = if visible.is_empty() {
                let minimum = natural.min(rem * 2.5 + padding);
                if room < minimum + leaf.min(rem * 4.) {
                    row = row
                        .child(self.ancestor_menu(cx))
                        .child(self.child_menu(&target, 1, cx));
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
        for (index, (target, label, slot)) in visible.into_iter().enumerate().rev() {
            let full = target.full();
            let button = Button::new(("file-ancestor", index))
                .small()
                .ghost()
                .px_1()
                .w(slot)
                .flex_shrink_0()
                .accessibility_label(format!("转到 {full}"))
                .disabled(self.busy)
                .child(path_label(label, full).text_color(cx.theme().muted_foreground));
            let arrow = self.child_menu(&target, index + 1, cx);
            row = row
                .child(button.on_click(cx.listener(move |files, _, window, cx| {
                    files.open_ancestor(target.clone(), window, cx);
                })))
                .child(arrow);
        }
        row.child(
            Button::new("file-location")
                .small()
                .ghost()
                .px_1()
                .flex_1()
                .min_w_0()
                .track_focus(self.focus)
                .accessibility_label(self.edit_label.clone())
                .disabled(!self.editable)
                .child(
                    path_label(current, format!("{} · Ctrl+L", self.path.full()).into()).flex_1(),
                )
                .when(remaining >= leaf + rem, |button| {
                    button.child(
                        Icon::new(gpui_kit::assets::IconName::Pencil)
                            .xsmall()
                            .text_color(cx.theme().muted_foreground),
                    )
                })
                .on_click(cx.listener(|files, _, window, cx| files.edit_path(window, cx))),
        )
        .child(self.child_menu(self.path, 0, cx))
    }
}
