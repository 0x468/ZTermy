use std::{cell::RefCell, rc::Rc};

use gpui_kit::{TestAppContext, VisualTestContext, px, size, test::TestWindowExt};
use ztermy::ssh::mux::{PaneInfo, WindowInfo};

use super::super::{
    Local, Operation,
    tests::{open, session},
};
use crate::app::tests::workspace;

fn picker(ui: &mut VisualTestContext) -> Rc<RefCell<Vec<Operation>>> {
    let mut info = session(8, 1, "active");
    let pane = |id, index, name: &str| PaneInfo {
        id,
        index,
        command: name.to_owned(),
    };
    info.views = vec![
        WindowInfo {
            id: 0,
            index: 3,
            name: "work".into(),
            focused: 0,
            layout: "b855,80x24,0,0{55x24,0,0,0,24x24,56,0,1}".parse().unwrap(),
            panes: vec![pane(1, 2, "nvim"), pane(0, 3, "bash")],
        },
        WindowInfo {
            id: 1,
            index: 4,
            name: "logs".into(),
            focused: 2,
            layout: "b25f,80x24,0,0,2".parse().unwrap(),
            panes: vec![pane(2, 1, "tail")],
        },
    ];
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
            pane: Some(1)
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
            pane: Some(2)
        }]
    ));
}

#[gpui_kit::test]
fn hidden_window_visits_its_focused_pane_without_restoring_everything(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let events = picker(ui);
    ui.update(|window, cx| window.click(("mux-window", 1usize), cx));
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Visit {
            session: 8,
            pane: Some(2)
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
            pane: None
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
            pane: Some(1)
        }]
    ));
}
