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
        identity: Default::default(),
        client: Default::default(),
        recovery: None,
        windows: Vec::new(),
        lines: Lines::default(),
    };
    let raw =
        "%begin 1 2 1\n%end 1 2 1\n%output %17 中文\\015\\012\\033[31m\\134\n%output %17 %exit\n";
    let mut bytes = Vec::new();
    for b in raw.as_bytes() {
        for event in control.receive(&[*b]).unwrap() {
            let Event::Data(17, data) = event else {
                panic!("wrong pane")
            };
            bytes.extend_from_slice(&data);
        }
    }
    assert_eq!(bytes, "中文\r\n\x1b[31m\\%exit".as_bytes());
    let messages = control
        .receive(b"%output %18 other\n%output %17 next\n")
        .unwrap();
    assert!(matches!(&messages[..],[Event::Data(18,x),Event::Data(17,y)] if x=="other"&&y=="next"));
    assert!(control.receive(b"%output %17 \\09\n").is_err());
}

#[test]
fn hidden_output_is_not_decoded_but_new_and_restored_panes_receive_the_same_packet() {
    let mut control = Control {
        identity: Default::default(),
        client: Default::default(),
        recovery: None,
        windows: Vec::new(),
        lines: Default::default(),
    };
    let messages = control
        .receive_for(
            b"%output %9 \\09\nzt @1 1 %2 b25f,80x24,0,0,2 \n%output %2 first\n",
            |_| false,
        )
        .unwrap();
    assert!(matches!(&messages[..],[Event::Added(_),Event::Data(2,line)] if line=="first"));
    control.restore(vec![7]);
    let reply = b"%begin 1 2 1\nzt-restore\n%end 1 2 1\n\
        %begin 1 3 1\n%7 1 0 0 0 1 0 0 0 0 0 0\n%end 1 3 1\n\
        %begin 1 4 1\n%end 1 4 1\n\
        %begin 1 5 1\nlast\n%end 1 5 1\n%output %7 live\n";
    let messages = control.receive_for(reply, |_| false).unwrap();
    assert!(
        matches!(&messages[..],[Event::Recovered(7,_),Event::RecoveryDone,Event::Data(7,line)] if line=="live")
    );
}

#[test]
fn a_paste_can_never_be_a_second_control_command() {
    assert_eq!(
        input(7, b"\x02\n;#\0\xff"),
        b"send-keys -t %7 -H 02 0a 3b 23 00 ff\n"
    );
}

#[test]
fn paste_after_attach_uses_one_private_buffer_and_one_paste_across_ssh_chunks() {
    let text = format!("{}字\r\";'{{\n\x1b\x03\0", "x".repeat(4095));
    let chunks = paste(3, &text).collect::<Vec<_>>();
    assert!(chunks.len() > 1);
    let line = String::from_utf8(chunks.concat()).unwrap();
    let (prefix, data) = line.split_once(" -- \"").unwrap();
    let name = prefix
        .strip_prefix("if-shell -F -t %3 '#{==:#{pane_id}/#{pane_dead},%3/0}' { set-buffer -b ")
        .unwrap();
    let data = data
        .strip_suffix(&format!("\" ; paste-buffer -p -d -b {name} -t %3 }}\n"))
        .unwrap();
    assert_eq!(
        data,
        format!(
            "{}\\345\\255\\227\\015\\042\\073\\047\\173\\012",
            "\\170".repeat(4095)
        )
    );
    assert!(
        !String::from_utf8(paste(3, "next").flatten().collect())
            .unwrap()
            .contains(name)
    );
    assert!(paste(3, "\x1b\x03\0").next().is_none());
}

#[test]
fn attach_restores_an_alternate_screen_and_cursor_with_protocol_markers_as_text() {
    let view = snapshot::View::parse(b"%9 3 5 2 1 0 1 0 0 0 1 0 3 1").unwrap();
    let start = view.render(
        &[
            Bytes::from("%end 1 2 3"),
            Bytes::new(),
            Bytes::from("hello"),
        ],
        &[Bytes::from("shell")],
    );
    assert_eq!(
        start,
        b"\x1b[1;1Hshell\x1b[0m\x1b[2;4H\x1b[?1049h\x1b[?25l\x1b[?1h\x1b[?1006h\x1b[1;1H%end 1 2 3\x1b[3;1Hhello\x1b[0m\x1b[3;6H"
            [..]
    );
}

#[test]
fn a_short_history_is_scrolled_off_the_top_before_repainting_the_prompt() {
    let view = snapshot::View::parse(b"%4 2 0 1 0 1 0 0 0 0 0 1").unwrap();
    let data = view.render(
        &[Bytes::from("earlier"), Bytes::new(), Bytes::from("prompt")],
        &[],
    );
    assert!(data.starts_with(b"earlier\r\n\r\n\x1b[0m\x1b[H"));
    assert!(data.ends_with(b"\x1b[2;1Hprompt\x1b[0m\x1b[2;1H"));
}
