use gpui_kit::{AppContext, TestAppContext};
use ztermy::ssh::{
    Endpoint,
    profiles::{Authentication, Login},
};

use super::SavedConnections;
use crate::app::{pane::Pane, theme};

#[gpui_kit::test]
fn a_secret_stays_with_the_open_account_only(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let login = |user| Login {
        endpoint: Endpoint::new("server.invalid", "22", user).unwrap(),
        auth: Authentication::Password,
        terminal: Default::default(),
    };
    let first = login("reader");
    let second = login("ops");
    cx.update(theme::init);
    cx.add_empty_window().update(|window, cx| {
        let saved = cx.new(|_| {
            let mut catalog = SavedConnections::new(Ok(std::env::temp_dir()));
            catalog.entries = [first.clone(), second.clone()].into();
            catalog
        });
        let transfers = cx.new(|_| crate::app::files::TransferCenter::new());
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
        });
    });
}
