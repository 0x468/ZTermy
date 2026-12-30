use super::*;

fn output(status: u32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

#[test]
fn discovery_counts_all_windows_and_panes_and_distinguishes_matching_prefixes() {
    let sessions = output(
        0,
        "tmux 3.0a\t300 $0 1700000000 0 @0%0%3/@2%2/ build\ntmux 3.3a\t300 $1 1700000000 0 @1%1/ build-2\nC $1 410 1700000001 client-410\n",
        "",
    )
    .sessions()
    .unwrap();
    let [build, second] = sessions.as_slice() else {
        panic!("expected two sessions");
    };
    assert_eq!(
        (build.id, build.windows, build.panes, build.attached),
        (0, 2, 3, 0)
    );
    assert_eq!(&*build.multiplexer, "tmux 3.0a");
    assert_eq!(&*second.multiplexer, "tmux 3.3a");
    assert_eq!(build.created, 1700000000);
    assert_eq!(Request::Attach(build.clone()).name().as_str(), "build");
    assert_eq!(
        (second.id, second.windows, second.panes, second.attached),
        (1, 1, 1, 1)
    );
    assert_eq!(second.name.as_str(), "build-2");
    assert!(end_command(second).is_err());
}

#[test]
fn both_actions_recheck_the_detached_snapshot_and_exact_id_on_the_server() {
    let row = "300 $4 1700000000 0 @0%0%3/@2%2/ build";
    let info = format!("tmux 3.0a\t{row}").parse().unwrap();
    let attach = attach_command(&info, false);
    let end = end_command(&info).unwrap();
    for command in [&attach, &end] {
        assert!(command.starts_with("if-shell -t '$4:' -F "));
        assert!(command.contains(&format!(
            "#{{==:{FORMAT} #{{W:#{{window_linked}}}},{row} 00}}"
        )));
        assert!(command.ends_with("'display-message -p stale'"));
    }
    assert!(attach.contains(r"'attach-session -t \$4'"));
    assert!(!attach.contains("new-session"));
    assert!(end.contains(r"'display-message -p matched ; kill-session -t \$4'"));
}

#[test]
fn invalid_targets_and_layouts_cannot_reach_the_shell() {
    for row in [
        "300 4 1700000000 0 @0%0/ build",
        "300 $4 1700000000 0 @0%0/ build';id",
        "300 $4 1700000000 0 @0%0'/ build",
        "300 $4 1700000000 0 @0%0/;$(id)/ build",
        "300 $4 1700000000 0 @0%0/@1/ build",
        "300 $4 1700000000 0 @0%0/@1%4 build",
        "300 $4 1700000000 0 @0%0/",
    ] {
        assert!(format!("tmux 3.3a\t{row}").parse::<SessionInfo>().is_err());
    }
}

#[test]
fn absent_server_is_empty_but_missing_tool_and_denied_socket_are_errors() {
    for message in [
        "error connecting to /tmp/tmux-1001/ztermy (No such file or directory)\n",
        "no server running on /tmp/tmux-1001/ztermy\n",
        "no current target\n",
    ] {
        let empty = output(1, "", message).sessions().unwrap();
        assert!(empty.is_empty());
    }
    let partial = output(
        1,
        "tmux 3.3a\t300 $0 123 0 @0%0/ build\n",
        "no current target\n",
    );
    assert!(partial.sessions().is_err());
    let denied = "error connecting to /tmp/tmux-1001/ztermy (Permission denied)";
    assert!(output(1, "", denied).sessions().is_err());
    let missing = output(127, "", "sh: tmux: not found");
    assert!(
        missing
            .sessions()
            .unwrap_err()
            .to_string()
            .contains("未找到 tmux")
    );
    assert!(Output::default().sessions().is_err());
}

#[test]
fn changes_require_a_matching_snapshot_and_a_successful_exit() {
    assert!(output(0, "stale\n", "").changed().is_err());
    assert!(output(0, "", "").changed().is_err());
    assert!(output(1, "matched\n", "").changed().is_err());
    assert!(output(0, "matched\n", "").changed().is_ok());
}
