use gpui_kit::{AppContext, TestAppContext};
use ztermy::ssh::{
    Endpoint,
    profiles::{Authentication, Change, Login},
};

use super::{SavedConnections, sidebar::HostSidebar};
use crate::app::{pane::Pane, theme};

pub(in crate::app) fn account(user: &str) -> Login {
    Login {
        name: String::new(),
        group: String::new(),
        tags: vec![],
        endpoint: Endpoint::new("server.invalid", "22", user).unwrap(),
        auth: Authentication::Password,
        protected: None,
        terminal: Default::default(),
    }
}

#[test]
fn bookmarking_a_live_session_respects_a_later_rename() {
    let mut catalog = SavedConnections::new(Ok(std::env::temp_dir()));
    let mut session = account("ops");
    session.name = "原名称".into();
    let mut saved = session.clone();
    saved.name = "华东".into();
    saved.group = "部署".into();
    saved.tags.push("生产".into());
    catalog.replace(Some(vec![saved.clone()].into()), Ok(Default::default()));
    assert!(matches!(catalog.bookmark_change(&session), Change::Remove(entry) if entry == saved));

    session.terminal.utf8_locale = !session.terminal.utf8_locale;
    let Change::Edit { before, after } = catalog.bookmark_change(&session) else {
        panic!("expected a terminal settings update");
    };
    assert_eq!(before, saved);
    saved.terminal = session.terminal;
    assert_eq!(after, saved);
}

#[test]
fn restoring_and_retrying_keep_the_pane_session_when_the_host_default_changes() {
    let mut catalog = SavedConnections::new(Ok(std::env::temp_dir()));
    let mut saved = account("ops");
    saved.name = "新名称".into();
    saved.terminal.utf8_locale = true;
    saved.terminal.mux = Some("default".parse().unwrap());
    catalog.replace(Some(vec![saved.clone()].into()), Ok(Default::default()));

    let mut pane = account("ops");
    for name in [Some("build"), None] {
        pane.terminal.mux = name.map(|value| value.parse().unwrap());
        let restored = catalog.restore_login(&pane).unwrap();
        assert_eq!(restored.terminal.mux, pane.terminal.mux);
        assert_eq!(restored.name, saved.name);
        assert!(restored.terminal.utf8_locale);
        assert_eq!(catalog.retry_login(&pane), pane);
        assert_eq!(catalog.account(&pane), Some(&saved));
    }
}

#[test]
fn retry_does_not_replay_a_different_password_for_the_same_account() {
    let mut catalog = SavedConnections::new(Ok(std::env::temp_dir()));
    let mut stored = account("reader");
    stored.save_fields(None, "old".to_owned().into()).unwrap();
    let mut session = account("reader");
    session
        .prepare("new".to_owned().into(), stored.protected.as_ref())
        .unwrap();
    catalog.replace(Some(vec![stored].into()), Ok(Default::default()));
    assert!(catalog.retry_login(&session).requires_secret());
    catalog.replace(Some(vec![session.clone()].into()), Ok(Default::default()));
    assert!(!catalog.retry_login(&session).requires_secret());
    catalog.entries = Default::default();
    assert!(catalog.retry_login(&session).requires_secret());
}

#[gpui_kit::test]
fn direct_login_waits_for_the_tab_refresh_and_rejects_a_replaced_password(cx: &mut TestAppContext) {
    use ztermy::ssh::profiles;

    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let mut old = account("ops");
    old.save_fields(None, "first".to_owned().into()).unwrap();
    let mut current = account("ops");
    current
        .save_fields(None, "second".to_owned().into())
        .unwrap();
    let mut peer = account("reader");
    peer.save_fields(None, "other".to_owned().into()).unwrap();
    profiles::write(path, Change::Save(old.clone())).unwrap();
    profiles::write(path, Change::Save(peer.clone())).unwrap();
    let catalog = cx.new(|_| SavedConnections::new(Ok(path.to_owned())));
    catalog.update(cx, |saved, cx| saved.refresh(cx));
    cx.run_until_parked();

    profiles::write(
        path,
        Change::Edit {
            before: old.clone(),
            after: current.clone(),
        },
    )
    .unwrap();
    let mut moved = peer.clone();
    moved.group = "生产".into();
    profiles::write(
        path,
        Change::Edit {
            before: peer.clone(),
            after: moved,
        },
    )
    .unwrap();
    let (mut replaced, mut unchanged) = catalog.update(cx, |saved, cx| {
        saved.refresh(cx);
        drop(saved.verify_login(&current, cx));
        (saved.verify_login(&old, cx), saved.verify_login(&peer, cx))
    });
    cx.run_until_parked();
    assert!(!replaced.try_recv().unwrap());
    assert!(unchanged.try_recv().unwrap());

    let file = path.join("connections.json");
    let data = std::fs::read(&file).unwrap();
    let mut approved = || {
        let mut result = catalog.update(cx, |saved, cx| saved.verify_login(&current, cx));
        cx.run_until_parked();
        result.try_recv().unwrap()
    };
    std::fs::write(&file, "{").unwrap();
    assert!(!approved());
    std::fs::write(&file, data).unwrap();
    assert!(approved());
    profiles::write(path, Change::Remove(current.clone())).unwrap();
    assert!(!approved());
}

#[gpui_kit::test]
fn replacing_a_quick_result_in_another_window_keeps_the_query_and_draft(cx: &mut TestAppContext) {
    use crate::app::{Workspace, tests::workspace};
    use gpui_kit::{base::Root, component::WindowExt, test::TestWindowExt};

    let (_runtime, ui) = workspace(cx);
    ui.run_until_parked();
    let (workspace, saved) = ui.update(|window, cx| {
        let workspace = Root::read(window, cx)
            .view()
            .clone()
            .downcast::<Workspace>()
            .unwrap();
        let saved = workspace.read(cx).shared.saved.clone();
        (workspace, saved)
    });
    let replace = |user: &str, saved: &mut SavedConnections| {
        saved.replace(Some(vec![account(user)].into()), Ok(Default::default()));
    };
    saved.update(ui, |saved, cx| {
        replace("ops", saved);
        cx.notify();
    });
    ui.simulate_keystrokes("ctrl-shift-h o p s");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find(("quick-sftp", 0usize)).visible());
    });
    saved.update(ui, |saved, cx| {
        replace("other", saved);
        cx.notify();
    });
    ui.simulate_keystrokes("enter");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert!(window.try_find(("quick-sftp", 0usize)).is_none());
        assert_eq!(workspace.read(cx).tabs.len(), 1);
    });
    ui.simulate_keystrokes("escape");
    ui.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.find(("quick-sftp", 0usize)).visible());
    });
}

#[gpui_kit::test]
fn reordering_recent_hosts_during_a_click_cannot_open_the_replacement(cx: &mut TestAppContext) {
    use super::{Hosts, OpenHost, access::Access, catalog::Scope, rows::ROW_HEIGHT};
    use gpui_kit::{Modifiers, MouseButton, point, px, size, test::TestWindowExt};
    use std::{cell::RefCell, rc::Rc};

    cx.update(theme::init);
    let first = account("first");
    let next = account("next");
    let access = Access {
        recent: vec![first.endpoint.clone(), next.endpoint.clone()],
        ..Access::default()
    };
    let saved = cx.new(|_| {
        let mut saved = SavedConnections::new(Ok(std::env::temp_dir()));
        saved.replace(Some(vec![first, next].into()), Ok(access));
        saved
    });
    let (hosts, ui) = cx.add_window_view(|window, cx| Hosts::new(saved.clone(), window, cx));
    let opened = Rc::new(RefCell::new(Vec::new()));
    ui.simulate_resize(size(px(300.), px(480.)));
    let slot = ui.update(|window, cx| {
        let log = opened.clone();
        cx.subscribe(&hosts, move |_, event: &OpenHost, _| {
            log.borrow_mut().push(event.0.endpoint.user.clone());
        })
        .detach();
        hosts.update(cx, |hosts, cx| {
            hosts.switch_scope(Scope::Recent, window, cx)
        });
        window.render_frame(cx);
        hosts.read(cx).list().rows.scroll_handle().bounds().origin
            + point(px(60.), ROW_HEIGHT * 0.5)
    });
    ui.simulate_mouse_down(slot, MouseButton::Left, Modifiers::default());
    saved.update(ui, |saved, cx| {
        let access = Access {
            recent: saved.access.recent.iter().rev().cloned().collect(),
            ..Access::default()
        };
        saved.replace(None, Ok(access));
        cx.notify();
    });
    ui.run_until_parked();
    ui.update(|window, cx| window.render_frame(cx));
    ui.simulate_mouse_up(slot, MouseButton::Left, Modifiers::default());
    assert!(opened.borrow().is_empty());
    ui.simulate_click(slot, Modifiers::default());
    assert_eq!(*opened.borrow(), ["next"]);
}

#[gpui_kit::test]
fn a_secret_stays_with_the_open_account_only(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let first = account("reader");
    let mut second = account("ops");
    second.group = "运维".into();
    cx.update(theme::init);
    cx.add_empty_window().update(|window, cx| {
        let saved = cx.new(|_| {
            let mut catalog = SavedConnections::new(Ok(std::env::temp_dir()));
            catalog.replace(
                Some(vec![first.clone(), second.clone()].into()),
                Ok(Default::default()),
            );
            catalog
        });
        let transfers = cx.new(crate::app::files::TransferCenter::new);
        let pane = cx.new(|cx| {
            Pane::new(
                crate::app::pane::Purpose::Terminal,
                runtime.handle().clone(),
                saved,
                transfers,
                window,
                cx,
            )
        });
        pane.update(cx, |pane, cx| {
            pane.choose_saved(&first, false, window, cx);
            pane.form
                .secret
                .update(cx, |input, cx| input.set_value("sample", window, cx));
            pane.toggle_group("运维", window, cx);
            assert_eq!(pane.form.secret.read(cx).value().as_str(), "sample");
            pane.toggle_group("运维", window, cx);
            let mut moved = first.clone();
            moved.group = "新组".into();
            pane.choose_saved(&moved, false, window, cx);
            assert!(!pane.form.secret.read(cx).value().is_empty());
            pane.choose_saved(&second, false, window, cx);
            assert!(pane.form.secret.read(cx).value().is_empty());
            pane.form
                .secret
                .update(cx, |input, cx| input.set_value("other", window, cx));
            pane.dismiss_saved_prompt(window, cx);
            assert!(pane.form.secret.read(cx).value().is_empty());

            pane.choose_saved(&second, false, window, cx);
            pane.saved.update(cx, |saved, _| {
                saved.replace(Some(vec![first.clone()].into()), Ok(Default::default()));
            });
            pane.connect(window, cx);
            assert!(pane.pending.is_none());
            assert!(matches!(pane.saved_view, super::SavedView::List));
        });
    });
}
