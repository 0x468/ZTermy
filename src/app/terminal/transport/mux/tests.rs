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
