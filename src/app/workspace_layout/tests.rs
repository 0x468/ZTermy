use gpui_kit::{px, size};

use super::{Dock, PanelLayout, Plan, Tool};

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
