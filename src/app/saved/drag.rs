use std::{cell::OnceCell, rc::Rc};

use gpui_kit::{component::ActiveTheme, prelude::FluentBuilder, *};
use ztermy::ssh::profiles::Login;

use super::{SavedList, sidebar::HostSidebar};
use crate::app::{
    edge_scroll::EdgeScroll,
    tab_order::{Marker, cancel_drag_on_escape, drag_label},
};

pub(super) struct HostDrag<V: HostSidebar>(OnceCell<Entity<Preview<V>>>);

struct Preview<V: HostSidebar> {
    owner: WeakEntity<V>,
    entries: Rc<[Login]>,
    source: usize,
    label: SharedString,
    offset: Point<Pixels>,
    edge: EdgeScroll,
    _escape: Subscription,
}

pub(super) fn attach<V: HostSidebar>(
    row: Stateful<Div>,
    source: usize,
    list: &SavedList,
    cx: &Context<V>,
) -> Stateful<Div> {
    let owner = cx.weak_entity();
    let entries = list.entries.clone();
    row.on_drag(HostDrag(OnceCell::new()), move |payload, offset, _, cx| {
        payload
            .0
            .get_or_init(|| {
                cx.new(|cx| {
                    cx.on_release(|view: &mut Preview<V>, _| view.edge.restore())
                        .detach();
                    let login = &entries[source];
                    let label = if login.name.is_empty() {
                        login.title()
                    } else {
                        login.name.clone()
                    };
                    Preview {
                        owner: owner.clone(),
                        entries: entries.clone(),
                        source,
                        label: label.into(),
                        offset,
                        edge: EdgeScroll::default(),
                        _escape: cancel_drag_on_escape(cx),
                    }
                })
            })
            .clone()
    })
}

impl<V: HostSidebar> Preview<V> {
    fn target<'a>(&self, owner: &'a V, window: &Window, cx: &App) -> Option<(Marker, &'a str)> {
        let list = owner.list();
        if owner.disabled(cx) || list.catalog.filtered || !Rc::ptr_eq(&self.entries, &list.entries)
        {
            return None;
        }
        let (area, group) = list
            .rows
            .drop_area(window.mouse_position(), |i| list.group_at(i))?;
        let group = group?;
        (group != self.entries[self.source].group).then_some((Marker::Merge(area), group))
    }
}

pub(super) fn drop_host<V: HostSidebar>(
    owner: &mut V,
    payload: &HostDrag<V>,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    let view = payload.0.get().unwrap();
    let preview = view.read(cx);
    if preview.owner != cx.weak_entity() {
        return;
    }
    if let Some((_, group)) = preview.target(owner, window, cx) {
        let group = group.to_owned();
        let entries = preview.entries.clone();
        let i = preview.source;
        view.update(cx, |preview, _| preview.edge.keep());
        owner.move_host(&entries[i], group, window, cx);
    }
}

impl<V: HostSidebar> Render for Preview<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div();
        };
        let owner = owner.read(cx);
        let list = owner.list();
        if !list.panel.is_rendered(window) {
            self.edge.restore();
            return div();
        }
        let mouse = window.mouse_position();
        let origin = mouse - self.offset;
        // Scrolling must also start over the source group if it fills the viewport.
        self.edge
            .track(mouse, &list.rows.scroll_handle(), Axis::Vertical, window);
        let target = self.target(owner, window, cx);
        div()
            .relative()
            .when_some(target, |layer, (marker, _)| {
                layer.child(marker.view(origin, cx))
            })
            .child(
                drag_label(origin, mouse, px(300.), window, cx)
                    .text_xs()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .child(self.label.clone()),
                    )
                    .when_some(target, |label, (_, group)| {
                        let name = if group.is_empty() { "未分组" } else { group };
                        label.child(div().flex_shrink_0().child("→")).child(
                            div()
                                .flex_shrink_0()
                                .max_w(px(155.))
                                .text_color(cx.theme().primary)
                                .truncate()
                                .text_ellipsis_middle()
                                .child(name.to_owned()),
                        )
                    }),
            )
    }
}
