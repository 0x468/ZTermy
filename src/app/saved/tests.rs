use gpui_kit::{AppContext, TestAppContext};
use ztermy::ssh::{
    Endpoint,
    profiles::{Authentication, Change, Login},
};

use super::SavedConnections;
use crate::app::{pane::Pane, theme};

fn account(user: &str) -> Login {
    Login {
        name: String::new(),
        endpoint: Endpoint::new("server.invalid", "22", user).unwrap(),
        auth: Authentication::Password,
        protected: None,
        terminal: Default::default(),
    }
}

#[test]
fn enter_prefers_the_actual_user_to_an_alias_or_a_different_case() {
    let mut named = account("reader");
    named.name = "ops@server.invalid".into();
    let entries = [named, account("Ops"), account("ops")];
    assert_eq!(
        super::list::matching_rows(&entries, "Ops@SERVER.invalid"),
        [1, 2, 0]
    );
    assert_eq!(
        super::list::matching_rows(&entries, "ops@server.invalid:22"),
        [2, 1]
    );
}

#[test]
fn bookmarking_a_live_session_respects_a_later_rename() {
    let mut catalog = SavedConnections::new(Ok(std::env::temp_dir()));
    let mut session = account("ops");
    session.name = "原名称".into();
    let mut saved = session.clone();
    saved.name = "华东".into();
    catalog.entries = [saved.clone()].into();
    assert!(matches!(catalog.bookmark_change(&session), Change::Remove(entry) if entry == saved));

    session.terminal.utf8_locale = !session.terminal.utf8_locale;
    let Change::Edit { before, after } = catalog.bookmark_change(&session) else {
        panic!("expected a terminal settings update");
    };
    assert_eq!(before, saved);
    assert_eq!(after.name, saved.name);
    assert_eq!(after.terminal, session.terminal);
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
    catalog.entries = [stored].into();
    assert!(catalog.retry_login(&session).requires_secret());
    catalog.entries = [session.clone()].into();
    assert!(!catalog.retry_login(&session).requires_secret());
    catalog.entries = Default::default();
    assert!(catalog.retry_login(&session).requires_secret());
}

#[gpui_kit::test]
fn a_secret_stays_with_the_open_account_only(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let first = account("reader");
    let second = account("ops");
    cx.update(theme::init);
    cx.add_empty_window().update(|window, cx| {
        let saved = cx.new(|_| {
            let mut catalog = SavedConnections::new(Ok(std::env::temp_dir()));
            catalog.entries = [first.clone(), second.clone()].into();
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
            pane.choose_saved(&first, false, window, cx);
            assert!(!pane.form.secret.read(cx).value().is_empty());
            pane.choose_saved(&second, false, window, cx);
            assert!(pane.form.secret.read(cx).value().is_empty());
            pane.form
                .secret
                .update(cx, |input, cx| input.set_value("other", window, cx));
            pane.dismiss_saved_prompt(window, cx);
            assert!(pane.form.secret.read(cx).value().is_empty());

            pane.choose_saved(&second, false, window, cx);
            pane.saved
                .update(cx, |saved, _| saved.entries = [first.clone()].into());
            pane.connect(window, cx);
            assert!(pane.pending.is_none());
            assert!(matches!(pane.saved_view, super::SavedView::List(_)));
        });
    });
}
