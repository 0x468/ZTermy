use super::*;
use crate::app::terminal::{Output, reports::Reports};
use bytes::Bytes;

#[test]
fn pty_reports_survive_every_boundary_without_echoes_or_screen_scraping() {
    let packet = b"error waiting? \x1b]0;title\x07\x1b]7501; state=working :state=blocked:kind=question:progress=43:msg=5ZCX\x1b\\";
    for split in 0..=packet.len() {
        let mut reports = Reports::default();
        let mut received = Vec::new();
        for chunk in [&packet[..split], &packet[split..]] {
            match reports.packet("", Bytes::copy_from_slice(chunk)) {
                Output::Data(_) => {}
                Output::Reported(
                    _,
                    changes,
                    Some(StatusChange {
                        live: Some(program),
                        ..
                    }),
                ) => {
                    assert!(changes.is_empty());
                    received.push(program);
                }
                _ => panic!(),
            }
        }
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].status, Status::Question);
        assert_eq!(received[0].message.as_deref(), Some("吗"));
        assert_eq!(received[0].progress, Some(43));
        assert!(matches!(
            reports.packet("", Bytes::from_static(packet)),
            Output::Data(_)
        ));
        assert!(matches!(
            reports.packet("", Bytes::from_static(b"\x1b[?1049h\x1b[!p\x1b[?1049l")),
            Output::Data(_)
        ));
        assert!(matches!(
            reports.packet("", Bytes::from_static(b"\x1b]133;A;cl=m\x07")),
            Output::Reported(
                _,
                _,
                Some(StatusChange {
                    live: None,
                    result: None
                })
            )
        ));
    }
}

#[test]
fn bad_reports_cannot_clear_a_valid_request_or_forge_an_extra_line() {
    let mut reports = Reports::default();
    reports.packet(
        "",
        Bytes::from_static(b"\x1b]7501;state=blocked:app=build\x07"),
    );
    let oversized = "x".repeat(LIMIT - b"\x1b]7501;state=clear:ext=".len());
    for body in [
        "state=clear:id=bad//id",
        "state=clear:id=bad?id",
        "state=clear:id=first/second/a/b/c/d/e/f/g",
        "state=clear:msg=YQo=",
        "state=clear:msg=woU=",
        "state=clear:msg=/w==",
        "state=clear:msg=??",
        "state=clear:title=YQ==:msg=a",
        "state=clear:msg=AA==:msg=YQ",
        "state=unknown",
        "state=clear\x18",
        &format!("state=clear:ext={oversized}"),
        &format!("state=clear:title={}", "YWFh".repeat(65)),
    ] {
        let packet = format!("\x1b]7501;{body}\x07");
        assert!(
            matches!(reports.packet("", Bytes::from(packet)), Output::Data(_)),
            "{body}"
        );
    }
    assert!(matches!(
        reports.packet("", Bytes::from_static(b"\x1b]7501;state=clear:id=\xff\x07")),
        Output::Data(_)
    ));
    reports.read("", b"\x1b");
    assert!(matches!(
        reports.packet("", Bytes::from_static(b"c")),
        Output::Reported(
            _,
            _,
            Some(StatusChange {
                live: None,
                result: None
            })
        )
    ));
}

#[test]
fn reset_in_a_coloured_stream_only_discards_records_before_it() {
    let input = b"\x1b]7501;state=error:id=old\x07\x1b[32m[42%]\x1b[m\x1bc\x1b]7501;state=working:id=new\x07";
    for split in 0..=input.len() {
        let mut reports = Reports::default();
        let mut last = None;
        for data in [&input[..split], &input[split..]] {
            if let Output::Reported(_, _, Some(status)) =
                reports.packet("", Bytes::copy_from_slice(data))
            {
                last = Some(status);
            }
        }
        let status = last.unwrap();
        assert!(status.result.is_none());
        assert_eq!(status.live.unwrap().id.as_ref(), "new");
    }
}

#[test]
fn children_keep_their_own_lifetime_and_only_inherit_the_nearest_app() {
    let mut programs = Programs::default();
    programs.report(b"state=idle:app=root");
    programs.report(b"state=working:id=build:app=make");
    programs.report(b"state=done:id=builder:msg=T0s");
    programs.report(b"state=blocked:kind=auth:id=build/test/run");
    let child = programs.take_change().unwrap().live.unwrap();
    assert_eq!(child.status, Status::Auth);
    assert_eq!(child.app.as_deref(), Some("make"));
    programs.report(b"state=clear:id=build");
    let result = programs.take_change().unwrap().result.unwrap();
    assert_eq!(result.app.as_deref(), Some("root"));
    assert_eq!(result.message.as_deref(), Some("OK"));
    programs.prompt();
    assert!(programs.take_change().is_none());
    programs.report(b"state=clear");
    assert!(programs.take_change().unwrap().result.is_none());
}

#[test]
fn progress_and_revealing_old_results_do_not_resurrect_unread_requests() {
    let mut programs = Programs::default();
    programs.report(b"id=check:state=blocked:kind=question");
    let waiting = programs.take_change().unwrap();
    let seen = waiting.unread(0).unwrap().notice;
    programs.report(b"id=check:state=blocked:kind=question:progress=18");
    assert!(programs.take_change().unwrap().unread(seen).is_none());
    programs.report(b"id=side:state=error");
    let error = programs.take_change().unwrap();
    assert_eq!(error.unread(seen).unwrap().status, Status::Error);
    let seen = error.unread(seen).unwrap().notice;
    assert_eq!(error.live.unwrap().status, Status::Question);
    programs.report(b"id=side:state=clear");
    assert!(programs.take_change().unwrap().unread(seen).is_none());
    programs.report(b"id=check:state=working");
    programs.report(b"id=check:state=blocked:kind=question");
    assert!(programs.take_change().unwrap().unread(seen).is_some());
}

#[test]
fn an_updated_job_survives_eviction_and_does_not_keep_omitted_fields() {
    let mut programs = Programs::default();
    for i in 0..RECORDS {
        programs.report(format!("id={i}:state=error:msg=WA==").as_bytes());
    }
    programs.report(b"id=0:state=blocked:kind=permission");
    programs.report(b"id=x:state=working");
    assert_eq!(programs.records.len(), RECORDS);
    assert!(!programs.records.iter().any(|p| &*p.id == "1"));
    let task = programs.take_change().unwrap().live.unwrap();
    assert_eq!(task.status, Status::Permission);
    assert_eq!(task.message, None);
}
