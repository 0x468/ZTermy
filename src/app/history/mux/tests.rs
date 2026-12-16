use super::{
    Identity, Purpose, Remote, Request, SavedPane, SessionInfo, TabContent, Target, Workspace,
};
use crate::app::{
    SessionTab, TaskTab,
    history::{Decision, Leaf},
    splits::{Edge, Splits},
};
use gpui_kit::{TestAppContext, base::Root, test::TestWindowExt};

#[test]
fn restore_follows_renames_but_rejects_recycled_session_ids() {
    let old: SessionInfo = "tmux 3.3a\t7 $2 110 0 @3%8%15/ logs".parse().unwrap();
    let renamed: SessionInfo = "tmux 3.3a\t7 $2 110 0 @4%15/@5%16/ deploy".parse().unwrap();
    let new: SessionInfo = "tmux 3.3a\t9 $2 110 0 @3%8%15/ logs".parse().unwrap();
    let mut target = SavedPane::new(old.identity(), 15, None);
    target.peers = vec![8, 15];
    assert!(target.clone().request(vec![new.clone()]).is_err());
    let Request::Restore(session, primary, ids) = target.request(vec![new, renamed]).unwrap()
    else {
        panic!()
    };
    assert_eq!(session.name.as_str(), "deploy");
    assert_eq!((primary, ids), (15, vec![8, 15]));
}

#[gpui_kit::test]
fn offline_connection_batches_only_matching_panes_and_reuses_the_original_leaf(
    cx: &mut TestAppContext,
) {
    let (_runtime, ui) = crate::app::tests::workspace(cx);
    let mut login = crate::app::saved::test_account("ops");
    login.terminal.mux = Some("build".parse().unwrap());
    let identity = Identity {
        server: 6,
        session: 1,
        created: 200,
    };
    let workspace = ui.update(|window, cx| {
        let workspace = Root::read(window, cx)
            .view()
            .clone()
            .downcast::<Workspace>()
            .unwrap();
        workspace.update(cx, |view, cx| {
            let sessions = [(3, "ops"), (3, "other"), (5, "ops")]
                .into_iter()
                .map(|(id, user)| {
                    let mut account = login.clone();
                    account.endpoint.user = user.into();
                    let mut remote = Remote::new(Purpose::Terminal, &account);
                    remote.mux = Some(Box::new(SavedPane::new(identity, id, None)));
                    SessionTab::offline(
                        Leaf {
                            target: Target::Remote(remote),
                            custom_name: None,
                            number: id,
                            focused: id == 5,
                        },
                        window,
                        cx,
                    )
                })
                .collect::<Vec<_>>();
            let mut tree = Splits::new(sessions[0].id());
            tree.insert(sessions[0].id(), Splits::new(sessions[1].id()), Edge::Right);
            tree.insert(
                sessions[1].id(),
                Splits::new(sessions[2].id()),
                Edge::Bottom,
            );
            view.tabs[0] = TaskTab::restored(sessions, 2, tree, view.tabs[0].panels);
            view.select(0, window, cx);
        });
        window.render_frame(cx);
        let current = workspace.read(cx).tabs[0].current();
        let TabContent::Offline(page) = &current.content else {
            panic!()
        };
        page.clone().update(cx, |_, cx| cx.emit(Decision::Open));
        workspace
    });
    ui.update(|window, cx| {
        workspace.update(cx, |view, cx| {
            let task = &view.tabs[0];
            let current = task.current();
            let pane = current.ssh().unwrap().read(cx);
            assert!(pane.pending.is_none());
            let batch = pane
                .restoring
                .as_deref()
                .unwrap()
                .resume_target(&login)
                .unwrap();
            assert_eq!((batch.pane, batch.peers), (5, vec![3, 5]));
            let keep = [task.sessions[1].id(), current.id()];
            view.clear_mux_history(&login, identity, &[3, 5], window, cx);
            let task = &view.tabs[0];
            assert_eq!(task.current().id(), keep[1]);
            let ids = task.sessions.iter().map(SessionTab::id).collect::<Vec<_>>();
            assert_eq!(ids, keep);
            let tree = task.snapshot(Some).unwrap();
            let mut leaves = Vec::new();
            tree.visit(|id| leaves.push(*id));
            assert_eq!(leaves, keep);
        });
        window.render_frame(cx);
    });
}
