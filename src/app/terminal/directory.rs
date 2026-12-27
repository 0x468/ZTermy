use russh_sftp::protocol::SftpString;

#[derive(Default, PartialEq)]
pub(in crate::app) struct ShellDirectory(pub Option<SftpString>);

pub(super) fn directory(host: &str, uri: &[u8], local: bool) -> Option<SftpString> {
    let uri = uri.strip_prefix(b"file://")?;
    let slash = uri.iter().position(|b| *b == b'/')?;
    let (authority, path) = uri.split_at(slash);
    if !authority.is_empty() {
        let authority = std::str::from_utf8(authority).ok()?;
        let reported = authority
            .strip_prefix('[')
            .and_then(|name| name.strip_suffix(']'))
            .filter(|_| host.contains(':'))
            .unwrap_or(authority);
        if !host.eq_ignore_ascii_case(reported) {
            return None;
        }
    }
    let mut decoded = Vec::with_capacity(path.len());
    let mut bytes = path.iter().copied();
    while let Some(byte) = bytes.next() {
        match byte {
            b'%' => {
                let digits = [bytes.next()?, bytes.next()?];
                let mut octet = [0];
                hex::decode_to_slice(digits, &mut octet).ok()?;
                if octet[0].is_ascii_control() || octet[0] == b'/' {
                    return None;
                }
                decoded.push(octet[0]);
            }
            b'#' | b'?' | b'\t' => return None,
            _ => decoded.push(byte),
        }
    }
    // file:///C:/... is a Windows file URI only on the local channel.
    if local
        && matches!(decoded.as_slice(), [b'/', drive, b':', b'/', ..] if drive.is_ascii_alphabetic())
    {
        return windows_path(&decoded[1..]);
    }
    Some(decoded.into())
}

pub(super) fn windows_path(bytes: &[u8]) -> Option<SftpString> {
    let raw = str::from_utf8(bytes).ok()?;
    let path = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw);
    if !std::path::Path::new(path).is_absolute() || path.contains(char::is_control) {
        return None;
    }
    Some(path.replace('/', "\\").into())
}

#[cfg(test)]
mod tests {
    use super::super::reports::{Change, MAX_URI, Reports};
    use super::*;

    #[test]
    fn split_reports_keep_path_bytes_and_the_last_complete_directory() {
        let packet =
            b"\x1b[0m\x1b]0;title\x07\x1b]7;file://HOST/logs/%E6%96%87%20a;b%23%ff\x1b\\$ ";
        for split in 0..=packet.len() {
            let mut reports = Reports::default();
            let first = reports.read("host", &packet[..split]);
            let second = reports.read("host", &packet[split..]);
            let mut changes = first.into_iter().chain(second);
            let Some(Change::Directory(_, Some(path))) = changes.next() else {
                panic!()
            };
            assert!(changes.next().is_none());
            assert_eq!(path.as_bytes(), b"/logs/\xe6\x96\x87 a;b#\xff");
        }
        let mut reports = Reports::default();
        let latest = reports.read("::1", b"\x1b]7;file:///tmp\x07\x1b]7;file://[::1]/\x07");
        assert_eq!(latest.len(), 2);
        assert!(
            matches!(&latest[0], Change::Directory(end, _) if *end == b"\x1b]7;file:///tmp\x07".len())
        );
        assert_eq!(
            latest[1],
            Change::Directory(
                b"\x1b]7;file:///tmp\x07\x1b]7;file://[::1]/\x07".len(),
                Some("/".into())
            )
        );
    }

    #[test]
    fn malformed_or_foreign_reports_revoke_the_jump_without_accepting_a_prefix() {
        for uri in [
            "file://other/tmp",
            "file://host:22/tmp",
            "file://user@host/tmp",
            "file://host",
            "file:///a?b",
            "file:///a#b",
            "file:///x%00",
            "file:///bad%2",
            "file:///x%2Fz",
            "file:///a%0a",
            "https://host/path",
        ] {
            let mut reports = Reports::default();
            let packet = format!("\x1b]7;file:///good\x07\x1b]7;{uri}\x07");
            assert!(
                matches!(
                    reports.read("host", packet.as_bytes()).last(),
                    Some(Change::Directory(_, None))
                ),
                "{uri}"
            );
        }
    }

    #[test]
    fn interrupted_reports_resume_at_the_next_introducer() {
        let mut reports = Reports::default();
        for byte in b"\x1b]7;file:///unfinished\x1b" {
            assert!(reports.read("a", &[*byte]).is_empty());
        }
        let packet = b"]7;file:///ok\x07";
        assert_eq!(
            reports.read("a", packet).pop(),
            Some(Change::Directory(packet.len(), Some("/ok".into())))
        );
        for cancel in [0x18, 0x1a] {
            assert!(reports.read("a", b"\x1b]7;file:///cancel").is_empty());
            assert_eq!(
                reports.read("a", &[cancel, 7])[0],
                Change::Directory(1, None)
            );
        }
        let oversized = format!("\x1b]7;file:///{}\x07", "x".repeat(MAX_URI));
        assert!(matches!(
            reports.read("a", oversized.as_bytes())[0],
            Change::Directory(_, None)
        ));
        assert!(reports.read("a", b"\x1b[32m]7;file:///fake\x07").is_empty());
    }

    #[test]
    fn only_local_shells_can_report_windows_paths() {
        let input = b"\x1b]7;file:///D:/temp/a%20b\x07\x1b]9;9;\"E:\\work\"\x1b\\";
        let mut local = Reports::local();
        let paths = local.read("host", input);
        assert!(
            matches!(&paths[0], Change::Directory(_, Some(p)) if p.as_bytes() == br"D:\temp\a b")
        );
        assert!(matches!(&paths[1], Change::Directory(_, Some(p)) if p.as_bytes() == br"E:\work"));
        let mut ssh = Reports::default();
        let paths = ssh.read("host", input);
        assert!(
            matches!(paths.as_slice(), [Change::Directory(_, Some(p))] if p.as_bytes() == b"/D:/temp/a b")
        );
        assert_eq!(windows_path(b"relative/path"), None);
    }
}
