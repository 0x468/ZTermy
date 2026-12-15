use super::*;

#[test]
fn session_names_cannot_select_another_target_or_execute_shell_syntax() {
    for value in [
        "-A",
        "",
        "dev:2",
        "$0",
        "foo*",
        "x;id",
        "abc\nkill-server",
        "$(id)",
        &"a".repeat(65),
    ] {
        assert!(value.parse::<SessionName>().is_err());
        assert!(serde_json::from_value::<SessionName>(serde_json::json!(value)).is_err());
    }
    let name = "build_1-a".parse::<SessionName>().unwrap();
    assert_eq!(serde_json::to_string(&name).unwrap(), r#""build_1-a""#);
}

#[test]
fn control_packets_can_split_inside_escapes_and_multibyte_text() {
    let mut control = Control {
        pane: 17,
        lines: Lines::default(),
        initial: Bytes::new(),
    };
    let raw =
        "%begin 1 2 1\n%end 1 2 1\n%output %17 中文\\015\\012\\033[31m\\134\n%output %17 %exit\n";
    let mut bytes = Vec::new();
    for b in raw.as_bytes() {
        bytes.extend_from_slice(&control.receive(&[*b]).unwrap());
    }
    assert_eq!(bytes, "中文\r\n\x1b[31m\\%exit".as_bytes());
    assert!(control.receive(b"%output %18 other\n").is_err());
    assert!(control.receive(b"%output %17 \\09\n").is_err());
}

#[test]
fn a_paste_can_never_be_a_second_control_command() {
    assert_eq!(
        input(7, b"\x02\n;#\0\xff"),
        b"send-keys -t %7 -H 02 0a 3b 23 00 ff\n"
    );
}

#[test]
fn paste_after_attach_uses_the_pty_mode_and_never_splits_a_character() {
    let text = format!("{}字\r\x1b\x03\0", "x".repeat(4095));
    let commands = paste(3, &text).collect::<Vec<_>>();
    assert_eq!(commands.len(), 2);
    assert_eq!(
        commands[1],
        b"set-buffer -b zt-3 -- \"\\345\\255\\227\\015\" ; paste-buffer -p -d -b zt-3 -t %3\n"
    );
}

#[test]
fn attach_restores_an_alternate_screen_and_cursor_and_keeps_pending_live_output() {
    let view = View::parse(b"%9 3 5 2 1 0 1 0 0 0 1").unwrap();
    let mut control = Control {
        pane: view.pane,
        lines: Lines::default(),
        initial: view.render(&[
            Bytes::from("%end 1 2 3"),
            Bytes::new(),
            Bytes::from("hello"),
        ]),
    };
    control.lines.push(b"%output %9 !\n%output %9 \\0");
    let start = control.initial().unwrap();
    assert_eq!(start, b"\x1b[?1049h\x1b[?25l\x1b[?1h\x1b[?1006h\x1b[1;1H%end 1 2 3\x1b[3;1Hhello\x1b[0m\x1b[3;6H!"[..]);
    assert_eq!(control.receive(b"15\n").unwrap(), b"\r"[..]);
}
