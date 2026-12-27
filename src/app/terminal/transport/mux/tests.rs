use super::*;

fn window() -> RemoteWindow {
    RemoteWindow {
        name: None,
        id: 0,
        focused: 0,
        active: true,
        layout: "8205,80x24,0,0{40x24,0,0,0,39x24,41,0,1}".parse().unwrap(),
    }
}

#[test]
fn a_live_status_is_visible_without_sending_late_replies_or_replaying_capture() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut router = Router::default();
    let packet = Bytes::from_static(b"\x1b]7501;state=blocked\x07");
    let (input, mut output) = router.port(&window(), 0, &tx, packet.clone()).channels;
    let sink = router.panes.get_mut(&0).unwrap();
    sink.data("host", packet);
    assert!(matches!(output.try_recv(), Ok(Output::Opened)));
    assert!(matches!(output.try_recv(), Ok(Output::Data(_))));
    assert!(
        matches!(output.try_recv(), Ok(Output::Reported(_, _, Some(change))) if change.live.is_some())
    );
    input.reply(crate::app::terminal::program::REPLY.to_vec());
    input.reply(b"\x1b[?62;4;6;22c".to_vec());
    input.send(Command::Input(b"y".to_vec())).unwrap();
    assert!(
        matches!(rx.try_recv(), Ok(Action::Forward(0, Command::Input(bytes))) if bytes == b"y")
    );
}

#[test]
fn detach_cannot_overtake_a_paste_from_the_same_terminal() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut router = Router::default();
    let port = router.port(&window(), 0, &tx, Bytes::new());
    port.channels.0.send(Command::Paste("last".into())).unwrap();
    port.endpoint.detach();
    assert!(matches!(rx.try_recv(),Ok(Action::Forward(0,Command::Paste(text))) if text=="last"));
    assert!(matches!(rx.try_recv(), Ok(Action::Detach)));
}

#[test]
fn a_backlogged_pane_preserves_resize_boundaries_without_blocking_its_neighbor() {
    let (tx, _) = mpsc::unbounded_channel();
    let weak = tx.downgrade();
    let mut router = Router::default();
    let panel = window();
    let mut left = router.port(&panel, 0, &tx, Bytes::new()).channels.1;
    let mut right = router.port(&panel, 1, &tx, Bytes::new()).channels.1;
    router.windows.insert(0, panel.layout);
    for _ in 0..OUTPUT_CAPACITY {
        router
            .event(Event::Data(0, Bytes::from_static(b"a")), "host", &weak)
            .unwrap();
    }
    let left_sink = router.panes.get_mut(&0).unwrap();
    left_sink.resize(GridSize::new(32, 24));
    left_sink.data("host", Bytes::from_static(b"b"));
    left_sink.data("host", Bytes::from_static(b"c"));
    router
        .event(Event::Data(1, Bytes::from_static(b"ready")), "host", &weak)
        .unwrap();
    assert!(matches!(right.try_recv(), Ok(Output::Opened)));
    assert!(matches!(right.try_recv(),Ok(Output::Data(b)) if b=="ready"));
    for _ in 0..OUTPUT_CAPACITY {
        left.try_recv().unwrap();
    }
    let sink = router.panes.get_mut(&0).unwrap();
    sink.flush("host");
    assert_eq!(sink.pending, 0);
    assert!(matches!(left.try_recv(),Ok(Output::Data(b)) if b=="a"));
    assert!(matches!(left.try_recv(),Ok(Output::Resized(size)) if size.cols==32));
    assert!(matches!(left.try_recv(),Ok(Output::Data(b)) if b=="bc"));
}

#[test]
fn a_remote_resize_keeps_cell_metrics_and_does_not_request_itself_again() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut router = Router::default();
    let mut endpoint = router.port(&window(), 0, &tx, Bytes::new()).endpoint;
    let requested = GridSize::new(55, 30).with_cell_pixels(13, 28);
    endpoint.grid(requested);
    assert!(matches!(rx.try_recv(),Ok(Action::Forward(0,Command::Resize(s))) if s==requested));
    let actual = GridSize::new(55, 23);
    endpoint.resized(actual);
    assert_eq!(endpoint.grid(requested), actual.with_cell_pixels(13, 28));
    assert!(rx.try_recv().is_err());
}

#[test]
fn recovering_a_closed_pane_preserves_its_live_neighbor_and_output_after_capture() {
    let (tx, mut actions) = mpsc::unbounded_channel();
    let weak = tx.downgrade();
    let mut router = Router {
        identity: mux::Identity {
            server: 9,
            session: 2,
            created: 18,
        },
        ..Router::default()
    };
    let mut panel = window();
    panel.name = Some("logs".into());
    let left = router.port(&panel, 0, &tx, Bytes::new());
    let mut right = router.port(&panel, 1, &tx, Bytes::new());
    drop(left);
    drop(tx);

    let (reply, mut refused) = oneshot::channel();
    assert!(!router.begin_recovery(&[0, 1], reply));
    assert!(refused.try_recv().unwrap().is_err());
    let (reply, mut result) = oneshot::channel();
    assert!(router.begin_recovery(&[0], reply));
    for event in [
        Event::Data(0, Bytes::from_static(b"before")),
        Event::Recovered(0, Bytes::from_static(b"snapshot")),
        Event::Data(1, Bytes::from_static(b"neighbor")),
        Event::Data(0, Bytes::from_static(b"after")),
        Event::RecoveryDone,
    ] {
        router.event(event, "host", &weak).unwrap();
    }

    let mut left = result.try_recv().unwrap().unwrap().remove(&0).unwrap();
    assert_eq!(left.name.as_deref(), Some("logs"));
    assert_eq!(left.endpoint.identity, router.identity);
    assert!(left.endpoint.same_session(&right.endpoint));
    assert!(matches!(right.channels.1.try_recv(), Ok(Output::Opened)));
    assert!(matches!(right.channels.1.try_recv(), Ok(Output::Data(b)) if b=="neighbor"));
    assert!(matches!(left.channels.1.try_recv(), Ok(Output::Opened)));
    assert!(matches!(left.channels.1.try_recv(), Ok(Output::Data(b)) if b=="snapshot"));
    assert!(matches!(left.channels.1.try_recv(), Ok(Output::Data(b)) if b=="after"));
    left.endpoint.focus();
    assert!(matches!(actions.try_recv(), Ok(Action::Select(0))));
    drop((left, right));
    assert!(weak.upgrade().is_none());
}

#[test]
fn a_pane_skipped_at_attach_can_join_without_restarting_the_visible_pty() {
    let (tx, _) = mpsc::unbounded_channel();
    let mut router = Router::default();
    let win = window();
    let mut first = router.port(&win, 0, &tx, Bytes::new());
    router.windows.insert(win.id, win.layout);
    router.names.insert(win.id, "logs".into());
    assert!(!router.visible(1));
    let (reply, mut result) = oneshot::channel();
    assert!(router.begin_recovery(&[1], reply));
    for event in [
        Event::Data(0, Bytes::from_static(b"live")),
        Event::Recovered(1, Bytes::from_static(b"held")),
        Event::RecoveryDone,
    ] {
        router.event(event, "host", &tx.downgrade()).unwrap();
    }
    let mut restored = result.try_recv().unwrap().unwrap().remove(&1).unwrap();
    assert!(restored.endpoint.same_session(&first.endpoint));
    assert_eq!(restored.name.as_deref(), Some("logs"));
    for (port, expected) in [(&mut first, "live"), (&mut restored, "held")] {
        assert!(matches!(port.channels.1.try_recv(), Ok(Output::Opened)));
        assert!(matches!(port.channels.1.try_recv(), Ok(Output::Data(b)) if b == expected));
    }
}

#[test]
fn a_partial_recovery_releases_its_ports_and_allows_a_retry() {
    let (tx, _actions) = mpsc::unbounded_channel();
    let weak = tx.downgrade();
    let mut router = Router::default();
    for id in [0, 1] {
        drop(router.port(&window(), id, &tx, Bytes::new()));
    }
    let (reply, mut result) = oneshot::channel();
    assert!(router.begin_recovery(&[0, 1], reply));
    let (overlap, mut refused) = oneshot::channel();
    assert!(!router.begin_recovery(&[1], overlap));
    assert!(refused.try_recv().unwrap().is_err());
    router
        .event(Event::Recovered(0, Bytes::new()), "host", &weak)
        .unwrap();
    assert!(matches!(
        result.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    router.event(Event::RecoveryDone, "host", &weak).unwrap();
    assert!(result.try_recv().unwrap().is_err());
    let (retry, _result) = oneshot::channel();
    assert!(router.begin_recovery(&[0], retry));
}

#[tokio::test]
async fn canceling_mid_batch_cannot_keep_the_last_control_sender_alive() {
    let (tx, mut actions) = mpsc::unbounded_channel();
    let weak = tx.downgrade();
    let mut router = Router::default();
    for id in [0, 1] {
        drop(router.port(&window(), id, &tx, Bytes::new()));
    }
    let (reply, result) = oneshot::channel();
    assert!(router.begin_recovery(&[0, 1], reply));
    router
        .event(Event::Recovered(0, Bytes::new()), "host", &weak)
        .unwrap();
    drop((tx, result));
    tokio::time::timeout(
        Duration::from_secs(1),
        Pending::release_unread(&mut router.pending, &router.panes, 0),
    )
    .await
    .unwrap();
    assert!(matches!(
        actions.try_recv(),
        Err(mpsc::error::TryRecvError::Disconnected)
    ));
}

#[tokio::test]
async fn a_flood_before_delivery_cannot_block_the_last_snapshot_reply() {
    let (tx, _actions) = mpsc::unbounded_channel();
    let weak = tx.downgrade();
    let mut router = Router::default();
    for id in [0, 1] {
        drop(router.port(&window(), id, &tx, Bytes::new()));
    }
    let (reply, mut result) = oneshot::channel();
    assert!(router.begin_recovery(&[0, 1], reply));
    router
        .event(Event::Recovered(0, Bytes::new()), "host", &weak)
        .unwrap();
    let sink = router.panes.get_mut(&0).unwrap();
    for _ in 1..OUTPUT_CAPACITY {
        sink.data("host", Bytes::from_static(b"busy"));
    }
    sink.data("host", Bytes::from(vec![b'x'; MAX_QUEUED]));
    let queued = sink.pending;
    tokio::time::timeout(
        Duration::from_secs(1),
        Pending::release_unread(&mut router.pending, &router.panes, queued),
    )
    .await
    .unwrap();
    let sink = router.panes.get_mut(&0).unwrap();
    sink.flush("host");
    assert_eq!(sink.pending, 0);
    router
        .event(Event::Recovered(1, Bytes::new()), "host", &weak)
        .unwrap();
    router.event(Event::RecoveryDone, "host", &weak).unwrap();
    assert!(result.try_recv().unwrap().is_err());
}
