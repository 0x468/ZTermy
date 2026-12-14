use std::{cell::Cell, rc::Rc, time::Duration};

use gpui_kit::{
    Bounds, Context, IntoElement, ParentElement, Pixels, Render, Styled, TestAppContext, Window,
    component::ElementExt, div, px, size, test::TestWindowExt,
};

use super::{Dock, PanelLayout, Plan, Tool, motion::Slide};

#[derive(Default)]
struct FileDock {
    layout: PanelLayout,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Render for FileDock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let slide = Slide::sample(
            cx.entity_id(),
            Some(Dock::Left),
            self.layout,
            self.layout.selected(Some(Dock::Left)),
            window,
            cx,
        );
        div().size_full().flex().children(slide.map(|slide| {
            let plan = Plan::new(slide.layout, window.viewport_size());
            let region = plan.regions[Dock::Left as usize].unwrap();
            let bounds = self.bounds.clone();
            let panel = div()
                .w(region.size)
                .on_prepaint(move |rect, _, _| bounds.set(Some(rect)));
            slide.clip(panel, region)
        }))
    }
}

#[gpui_kit::test]
fn closing_retains_the_file_list_and_reverses_without_a_jump(cx: &mut TestAppContext) {
    cx.update(crate::app::theme::init);
    let (dock, ui) = cx.add_window_view(|_, _| FileDock::default());
    ui.simulate_resize(size(px(940.), px(540.)));
    let mut frame = |open, ms| {
        ui.background_executor
            .advance_clock(Duration::from_millis(ms));
        ui.update(|window, cx| {
            dock.update(cx, |dock, _| dock.layout.sync_files(open));
            window.render_frame(cx);
            dock.read(cx).bounds.take()
        })
    };
    assert!(frame(false, 0).is_none());
    frame(true, 0);
    let open = frame(true, 250).unwrap();
    assert_eq!(frame(false, 0).unwrap(), open);
    let closing = frame(false, 55).unwrap();
    assert_eq!(closing.size, open.size);
    assert!(closing.right() > px(0.) && closing.right() < open.right());
    assert_eq!(frame(true, 0).unwrap(), closing);
    assert!(frame(true, 40).unwrap().right() > closing.right());
    frame(false, 0);
    assert!(frame(false, 250).is_none());
}

#[test]
fn saved_order_survives_switching_tabs_and_hiding_ssh_files() {
    use Tool::{Files, Hosts, Transfers};

    let group = PanelLayout::default()
        .place(Hosts, Dock::Left)
        .place(Files, Dock::Left)
        .place(Transfers, Dock::Left);
    // The local shell has two headers. Dropping after transfers must skip Files.
    let ordered = group.insert(Hosts, Dock::Left, 2, false).unwrap();
    let selected = ordered.place(Transfers, Dock::Left);
    let saved = tempfile::tempdir().unwrap();
    selected.save(saved.path()).unwrap();
    let restored = PanelLayout::load(saved.path()).unwrap();
    assert_eq!(restored.compact(), Some(Transfers));
    assert!(
        restored
            .tabs(Some(Dock::Left))
            .eq([Files, Transfers, Hosts])
    );
    assert!(restored.available(false).tabs(None).eq([Transfers, Hosts]));
    // Neither half of the current slot should activate an unselected tab.
    assert!(restored.insert(Hosts, Dock::Left, 1, false).is_none());
    assert!(restored.insert(Hosts, Dock::Left, 2, false).is_none());
}

#[test]
fn changing_host_or_shell_keeps_the_group_and_restores_the_remote_tool() {
    let mut task = PanelLayout::default()
        .place(Tool::Hosts, Dock::Left)
        .place(Tool::Files, Dock::Left);
    let local = task.available(false);
    assert_eq!(local.compact(), Some(Tool::Hosts));
    assert!(task.files_selected());

    // A terminal path should re-select the file tab without moving it.
    task = task.place(Tool::Hosts, Dock::Left);
    task.sync_files(false);
    assert!(task.visible(Tool::Files));
    task.sync_files(true);
    assert!(task.files_selected());
    assert_eq!(task.position(Tool::Files), Dock::Left);
    task.sync_files(false);
    assert_eq!(task.compact(), Some(Tool::Hosts));
    assert!(!task.visible(Tool::Files));
}

#[test]
fn squeezing_wide_docks_preserves_the_terminal_and_the_saved_sizes() {
    let mut layout = PanelLayout::default()
        .place(Tool::Hosts, Dock::Left)
        .place(Tool::Files, Dock::Right);
    layout.resize(Dock::Left, px(556.));
    layout.resize(Dock::Right, px(410.));
    let extents = |width| {
        let plan = Plan::new(layout, size(px(width), px(500.)));
        let [Some(l), Some(r), _] = plan.regions else {
            unreachable!()
        };
        (l.size, r.size)
    };
    assert_eq!(extents(760.), (px(260.), px(260.)));
    assert_eq!(extents(1100.), (px(450.), px(410.)));
    assert_eq!(extents(1400.), (px(556.), px(410.)));
}
