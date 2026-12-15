use std::{cell::RefCell, rc::Rc};

use gpui_kit::{TestAppContext, VisualTestContext, px, size, test::TestWindowExt};
use ztermy::ssh::mux::{PaneInfo, WindowInfo};

use super::super::{
    Change, Destination, Local, Operation, Selection, SessionInfo,
    tests::{open, session},
};
use crate::app::tests::workspace;

fn fixture() -> SessionInfo {
    let mut info = session(8, 1, "active");
    let pane = |id, index, name: &str| PaneInfo {
        id,
        index,
        command: name.to_owned(),
    };
    info.views = vec![
        WindowInfo {
            automatic: false,
            id: 0,
            index: 3,
            name: "work".into(),
            focused: 0,
            layout: "b855,80x24,0,0{55x24,0,0,0,24x24,56,0,1}".parse().unwrap(),
            panes: vec![pane(1, 2, "nvim"), pane(0, 3, "bash")],
        },
        WindowInfo {
            automatic: false,
            id: 1,
            index: 4,
            name: "logs".into(),
            focused: 2,
            layout: "b25f,80x24,0,0,2".parse().unwrap(),
            panes: vec![pane(2, 1, "tail")],
        },
    ];
    info
}

fn picker(ui: &mut VisualTestContext) -> Rc<RefCell<Vec<Operation>>> {
    let info = fixture();
    let (panel, events) = open(ui, vec![]);
    panel.update(ui, |manager, cx| {
        manager.known.insert(
            info.identity(),
            Local {
                active: Some(0),
                visible: [0, 1].into_iter().collect(),
                proportions: Default::default(),
            },
        );
        manager.loaded(Ok(vec![info]), cx);
    });
    ui.update(|window, cx| window.render_frame(cx));
    events
}

#[gpui_kit::test]
fn preview_tracks_split_proportions_and_visits_the_clicked_pane(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_resize(size(px(455.), px(420.)));
    let events = picker(ui);
    ui.update(|window, cx| {
        let left = window.find(("mux-pane", 0usize)).bounds();
        let right = window.find(("mux-pane", 1usize)).bounds();
        assert!(left.right() < right.left());
        assert!(left.size.width > right.size.width * 2.);
        window.click(("mux-pane", 1usize), cx);
    });
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Visit {
            session: 8,
            target: Selection::Window(0, 1),
            destination: Destination::Here
        }]
    ));
}

#[gpui_kit::test]
fn list_filters_commands_and_keeps_the_remote_id_when_indices_differ(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let events = picker(ui);
    ui.update(|window, cx| window.click("mux-list", cx));
    ui.simulate_keystrokes("ctrl-f t a i l down");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("mux-window", 1usize)).is_none());
        assert!(window.try_find(("mux-pane", 0usize)).is_none());
        assert_eq!(window.find(("mux-pane", 2usize)).focused(), Some(true));
        window.press("enter", cx);
    });
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Visit {
            session: 8,
            target: Selection::Window(1, 2),
            destination: Destination::Here
        }]
    ));
}

#[gpui_kit::test]
fn hidden_window_visits_its_focused_pane_without_restoring_everything(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let events = picker(ui);
    ui.update(|window, cx| window.click(("mux-window", 1usize), cx));
    assert!(events.borrow().is_empty());
    ui.update(|window, cx| {
        assert_eq!(window.find(("mux-window", 1usize)).focused(), Some(true));
        window.press("enter", cx);
    });
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Visit {
            session: 8,
            target: Selection::Window(1, 2),
            destination: Destination::Here
        }]
    ));
}

#[gpui_kit::test]
fn restore_remaining_does_not_pick_a_single_pane(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let events = picker(ui);
    ui.update(|window, cx| window.click(("mux-restore", 8usize), cx));
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Visit {
            session: 8,
            target: Selection::All,
            destination: Destination::Here
        }]
    ));
}

#[gpui_kit::test]
fn enter_on_a_pane_address_visits_instead_of_creating_a_session(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let events = picker(ui);
    ui.simulate_input("3.2");
    ui.simulate_keystrokes("enter");
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Visit {
            session: 8,
            target: Selection::Window(0, 1),
            destination: Destination::Here
        }]
    ));
}

#[gpui_kit::test]
fn detached_search_expands_temporarily_and_refresh_retains_explicit_disclosure(
    cx: &mut TestAppContext,
) {
    let (_runtime, ui) = workspace(cx);
    let mut info = fixture();
    info.attached = 0;
    let (panel, events) = open(ui, vec![info.clone()]);
    ui.update(|window, _| assert!(window.try_find(("mux-window", 1usize)).is_none()));
    ui.simulate_input("tail");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("mux-window", 0usize)).is_none());
        assert!(window.find(("mux-window", 1usize)).visible());
        window.press("escape", cx);
        assert!(window.try_find(("mux-window", 1usize)).is_none());
        window.click(("mux-toggle", 8usize), cx);
        window.press("f5", cx);
    });
    info.name = "renamed".parse().unwrap();
    panel.update(ui, |panel, cx| panel.loaded(Ok(vec![info]), cx));
    ui.update(|window, cx| {
        window.render_frame(cx);
        window.double_click(("mux-window", 0usize), cx);
    });
    assert!(matches!(
        events.borrow().as_slice(),
        [
            Operation::Refresh,
            Operation::Visit {
                session: 8,
                target: Selection::Window(0, 0),
                destination: Destination::Here
            }
        ]
    ));
}

#[gpui_kit::test]
fn detached_thumbnail_menu_can_open_only_one_pane(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let mut info = fixture();
    info.attached = 0;
    let (_, events) = open(ui, vec![info]);
    ui.update(|window, cx| {
        window.click(("mux-toggle", 8usize), cx);
        window.right_click(("mux-pane", 1usize), cx);
    });
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        let mut menu = window.within("popup-menu");
        menu.press("down", cx);
        menu.press("down", cx);
        menu.press("enter", cx);
    });
    ui.run_until_parked();
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Visit {
            session: 8,
            target: Selection::Pane(1),
            destination: Destination::Tab
        }]
    ));
}

#[gpui_kit::test]
fn ending_a_window_requires_confirmation_and_uses_remote_id(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let events = picker(ui);
    ui.update(|window, cx| window.click(("mux-window-more", 1usize), cx));
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        let mut menu = window.within("popup-menu");
        menu.press("up", cx);
        menu.press("enter", cx);
    });
    ui.run_until_parked();
    assert!(events.borrow().is_empty());
    ui.simulate_keystrokes("enter");
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Change(info, Change::KillWindow(1))] if info.id == 8
    ));
}

#[gpui_kit::test]
fn another_client_makes_even_a_local_session_read_only(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let mut info = fixture();
    info.attached = 2;
    let (panel, events) = open(ui, vec![]);
    panel.update(ui, |manager, cx| {
        manager.known.insert(
            info.identity(),
            Local {
                active: Some(0),
                visible: [0, 1].into_iter().collect(),
                proportions: Default::default(),
            },
        );
        manager.loaded(Ok(vec![info]), cx);
    });
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("mux-open", 8usize)).is_none());
        assert!(window.try_find(("mux-session-more", 8usize)).is_none());
        assert!(window.try_find(("mux-window-more", 0usize)).is_none());
        assert!(window.find(("mux-pane", 1usize)).visible());
        window.click(("mux-pane", 1usize), cx);
        window.right_click(("mux-pane", 1usize), cx);
    });
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
    });
    ui.simulate_input("3.2");
    ui.simulate_keystrokes("enter");
    assert!(events.borrow().is_empty());
}

#[gpui_kit::test]
fn rename_window_keeps_prompt_for_invalid_name(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let events = picker(ui);
    ui.update(|window, cx| window.right_click(("mux-window", 1usize), cx));
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        let mut menu = window.within("popup-menu");
        menu.press("up", cx);
        menu.press("up", cx);
        menu.press("enter", cx);
    });
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        window.input("bad;name", cx);
        window.press("enter", cx);
        assert!(events.borrow().is_empty());
        window.press("ctrl-a", cx);
        window.input("构建日志", cx);
        window.press("enter", cx);
    });
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Change(info, Change::RenameWindow(1, name))] if info.id == 8 && name == "构建日志"
    ));
}

#[gpui_kit::test]
fn folding_clips_the_layout_and_shrinks_the_dialog_in_the_same_transition(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    let (_runtime, ui) = workspace(cx);
    let _events = picker(ui);
    let (duration, expanded) = ui.update(|window, cx| {
        cx.set_reduce_motion(false);
        let height = window.find("mux-sessions").bounds().size.height;
        window.click(("mux-toggle", 8usize), cx);
        (cx.theme().motion_tokens().duration_normal, height)
    });
    ui.background_executor.advance_clock(duration / 2);
    let halfway = ui.update(|window, cx| {
        window.render_frame(cx);
        window.find("mux-sessions").bounds().size.height
    });
    ui.background_executor.advance_clock(duration);
    ui.update(|window, cx| {
        window.render_frame(cx);
        let closed = window.find("mux-sessions").bounds().size.height;
        assert!(closed < halfway && halfway < expanded);
        assert!(window.try_find(("mux-pane", 0usize)).is_none());
        assert_eq!(closed, px(56.));
    });
}
