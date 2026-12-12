use gpui_kit::{px, size};

use super::{Dock, PanelLayout, Plan, Tool};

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
