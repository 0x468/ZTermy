use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    AppContext, Entity, TestAppContext, VisualTestContext, base::Root, component::WindowExt, px,
    size, test::TestWindowExt,
};

use super::{Local, Manager, Operation, Request, Selection, SessionInfo, State, Workspace};
use crate::app::tests::workspace;

pub(super) fn session(id: usize, attached: usize, name: &str) -> SessionInfo {
    format!("tmux 3.3a\t300 ${id} 1700000000 {attached} @0%0%1/@1%2/ {name}")
        .parse()
        .unwrap()
}

pub(super) fn open(
    ui: &mut VisualTestContext,
    sessions: Vec<SessionInfo>,
) -> (Entity<Manager>, Rc<RefCell<Vec<Operation>>>) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let panel = ui.update(|window, cx| {
        let owner = Root::read(window, cx)
            .view()
            .clone()
            .downcast::<Workspace>()
            .unwrap();
        let known = sessions
            .iter()
            .filter(|s| s.name.as_str() == "active" && s.attached == 1)
            .map(|s| {
                (
                    s.identity(),
                    Local {
                        active: Some(0),
                        visible: [0, 1, 2].into_iter().collect(),
                        proportions: Default::default(),
                    },
                )
            })
            .collect();
        let panel = cx.new(|cx| Manager::new(known, window, cx));
        let log = events.clone();
        cx.subscribe(&panel, move |_, op: &Operation, _| {
            log.borrow_mut().push(op.clone());
        })
        .detach();
        panel.update(cx, |manager, cx| manager.loaded(Ok(sessions), cx));
        owner.update(cx, |workspace, cx| {
            workspace.show_manager(panel.clone(), "user@host".into(), window, cx);
        });
        panel
    });
    ui.update(|window, cx| window.render_frame(cx));
    (panel, events)
}

#[gpui_kit::test]
fn enter_cannot_take_over_a_busy_session_or_detach_the_current_one(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let (_, events) = open(ui, vec![session(0, 1, "active"), session(1, 1, "busy")]);
    ui.update(|window, _| {
        assert!(window.try_find(("mux-open", 1usize)).is_none());
        assert!(window.try_find(("mux-end", 0usize)).is_none());
        assert!(window.try_find(("mux-end", 1usize)).is_none());
    });
    ui.simulate_keystrokes("b u s y enter escape a c t i v e enter");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert!(events.borrow().is_empty());
        window.click(("mux-open", 0usize), cx);
    });
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Hide {
            session: 0,
            target: Selection::All
        }]
    ));
}

#[gpui_kit::test]
fn takeover_requires_confirmation_and_cancel_leaves_the_manager_open(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let (_, events) = open(ui, vec![session(0, 1, "active"), session(1, 2, "busy")]);
    ui.update(|window, cx| {
        assert!(window.try_find(("mux-takeover", 0usize)).is_none());
        window.click(("mux-takeover", 1usize), cx);
    });
    ui.simulate_keystrokes("escape");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert!(events.borrow().is_empty());
        window.click(("mux-takeover", 1usize), cx);
        window.render_frame(cx);
        window.click("confirm-takeover", cx);
    });
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Open(Request::TakeOver(occupied))]
            if occupied.session.id == 1 && occupied.session.attached == 2
    ));
}

#[gpui_kit::test]
fn enter_uses_the_exact_remote_session_and_rejects_invalid_new_names(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let (_, events) = open(ui, vec![session(0, 0, "build1"), session(1, 0, "build")]);
    ui.simulate_input("not valid");
    ui.simulate_keystrokes("enter escape b u i l d enter");
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Open(Request::Attach(info))] if info.id == 1 && info.panes == 3
    ));
}

#[gpui_kit::test]
fn failed_refresh_blocks_creation_and_retry_keeps_the_name(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let (panel, events) = open(ui, vec![]);
    ui.simulate_keystrokes("n e w f5 f5 enter");
    panel.update(ui, |manager, cx| {
        manager.loaded(Err(anyhow::anyhow!("远端未安装 tmux")), cx);
    });
    ui.simulate_keystrokes("enter f5");
    panel.update(ui, |manager, cx| manager.loaded(Ok(vec![]), cx));
    ui.simulate_keystrokes("enter");
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Refresh, Operation::Refresh, Operation::Open(Request::Create(name))]
        if name.as_str() == "new"
    ));
}

#[gpui_kit::test]
fn escape_clears_the_query_then_closes_and_cancels_a_pending_read(cx: &mut TestAppContext) {
    let (runtime, ui) = workspace(cx);
    let (panel, _) = open(ui, vec![]);
    ui.simulate_keystrokes("a f5 escape");
    let read = runtime.spawn(std::future::pending::<()>());
    panel.update(ui, |manager, cx| {
        assert!(manager.field.read(cx).value().is_empty());
        assert!(matches!(manager.state, State::Loading));
        manager.query = Some(read.abort_handle());
    });
    drop(panel);
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx));
    });
    let result = runtime
        .block_on(async { tokio::time::timeout(std::time::Duration::from_secs(1), read).await });
    assert!(matches!(result, Ok(Err(_))));
}

#[gpui_kit::test]
fn ending_a_detached_remote_session_requires_a_second_decision(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let (_, events) = open(ui, vec![session(0, 0, "build")]);
    ui.update(|window, cx| window.click(("mux-end", 0usize), cx));
    ui.simulate_keystrokes("escape");
    ui.simulate_keystrokes("ctrl-f down");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(events.borrow().is_empty());
        assert!(window.has_active_dialog(cx));
        window.press("tab", cx);
        assert_eq!(window.find(("mux-end", 0usize)).focused(), Some(true));
        window.press("enter", cx);
    });
    assert!(events.borrow().is_empty());
    ui.simulate_keystrokes("enter");
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::End(info)] if info.name.as_str() == "build"
    ));
}

#[gpui_kit::test]
fn enter_activates_the_focused_toolbar_button(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    let (panel, events) = open(ui, vec![]);
    ui.update(|window, cx| {
        window.press("tab", cx);
        assert_eq!(window.find("mux-refresh").focused(), Some(true));
        window.press("enter", cx);
    });
    assert!(matches!(events.borrow().as_slice(), [Operation::Refresh]));
    panel.update(ui, |manager, cx| manager.loaded(Ok(vec![]), cx));
    ui.simulate_keystrokes("ctrl-f n e w");
    ui.update(|window, cx| {
        window.press("tab", cx);
        assert_eq!(window.find("mux-create").focused(), Some(true));
        window.press("enter", cx);
    });
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Refresh, Operation::Open(Request::Create(name))] if name.as_str() == "new"
    ));
}

#[gpui_kit::test]
fn arrow_navigation_reveals_the_target_and_skips_busy_sessions(cx: &mut TestAppContext) {
    let (_runtime, ui) = workspace(cx);
    ui.simulate_resize(size(px(455.), px(420.)));
    let mut rows: Vec<_> = (0..10)
        .map(|id| session(id, 0, &format!("build-{id}")))
        .collect();
    rows.push(session(10, 1, "busy"));
    let (_, events) = open(ui, rows);
    ui.simulate_keystrokes("up");
    ui.update(|window, cx| {
        window.render_frame(cx);
        let viewport = window.find("mux-sessions").bounds();
        let last = window.find(("mux-open", 9usize));
        assert_eq!(last.focused(), Some(true));
        assert!(last.bounds().bottom() <= viewport.bottom());
        // Kit buttons activate on key release.
        window.press("enter", cx);
    });
    assert!(matches!(
        events.borrow().as_slice(),
        [Operation::Open(Request::Attach(info))] if info.id == 9
    ));
}
