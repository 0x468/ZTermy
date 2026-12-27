//! Both the switcher and the tab preview show the full task, including panes hidden by zoom.
use std::rc::Rc;

use gpui_kit::{component::ActiveTheme, *};

use super::TaskTab;

const MAP_WIDTH: Pixels = px(24.);
const MAP_HEIGHT: Pixels = px(14.);
pub(super) type PaneMap = Rc<[(EntityId, Bounds<Pixels>)]>;

pub(super) fn position_name(layout: &PaneMap, id: EntityId) -> Option<&'static str> {
    let rect = layout.iter().find(|(pane, _)| *pane == id)?.1;
    let sides = |start: Pixels, end: Pixels, extent: Pixels| match (start == px(0.), end == extent)
    {
        (true, false) => -1,
        (false, true) => 1,
        _ => 0,
    };
    Some(
        match (
            sides(rect.left(), rect.right(), MAP_WIDTH),
            sides(rect.top(), rect.bottom(), MAP_HEIGHT),
        ) {
            (-1, -1) => "左上",
            (-1, 1) => "左下",
            (1, -1) => "右上",
            (1, 1) => "右下",
            (-1, _) => "左侧",
            (1, _) => "右侧",
            (_, -1) => "上方",
            (_, 1) => "下方",
            _ => return None,
        },
    )
}

pub(super) fn pane_marker(layout: &PaneMap, id: EntityId, cx: &App) -> Div {
    let active = cx.theme().primary;
    let other = cx.theme().muted_foreground.opacity(0.35);
    div()
        .relative()
        .flex_shrink_0()
        .w(MAP_WIDTH)
        .h(MAP_HEIGHT)
        .children(layout.iter().map(|&(pane, area)| {
            div()
                .absolute()
                .left(area.left())
                .top(area.top())
                .w(area.size.width)
                .h(area.size.height)
                .rounded(px(1.))
                .bg(if pane == id { active } else { other })
        }))
}

impl TaskTab {
    pub(super) fn pane_map(&self, viewport: Size<Pixels>) -> PaneMap {
        let project = |start: Pixels, end: Pixels, span: Pixels, extent: Pixels| {
            let gap = px(1.);
            let scale = (extent + gap) / span;
            let start = (start * scale).round().min(extent - gap);
            let length = (end * scale).round() - start - gap;
            (start, length.max(gap))
        };
        let mut panes = self
            .full_layout(Bounds::new(Point::default(), viewport))
            .panes;
        for (_, rect) in &mut panes {
            let (x, w) = project(rect.left(), rect.right(), viewport.width, MAP_WIDTH);
            let (y, h) = project(rect.top(), rect.bottom(), viewport.height, MAP_HEIGHT);
            *rect = Bounds::new(point(x, y), size(w, h));
        }
        PaneMap::from(panes)
    }
}
