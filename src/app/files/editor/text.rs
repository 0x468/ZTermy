use anyhow::{Context, Result, ensure};
use gpui_kit::component::input::Rope;
use ztermy::ssh::edit::LIMIT;

const MAX_LINE: usize = 16 * 1024;
const MAX_ROWS: usize = 50_000;

pub(super) fn check_layout(value: &str) -> Result<()> {
    ensure!(value.len() <= LIMIT, "编辑文件不能超过 1 MiB");
    let value = value.strip_prefix('\u{feff}').unwrap_or(value);
    for (index, line) in value.lines().enumerate() {
        ensure!(index < MAX_ROWS, "文本超过 50,000 行");
        ensure!(line.len() <= MAX_LINE, "单行超过 16 KiB");
    }
    Ok(())
}

const BOM: &[u8] = b"\xef\xbb\xbf";

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Format {
    bom: bool,
    crlf: bool,
}

fn is_binary(c: char) -> bool {
    c.is_control() && !matches!(c, '\t' | '\r' | '\n')
}

pub(super) fn validate(bytes: &[u8]) -> Result<&str> {
    let value = std::str::from_utf8(bytes).context("仅支持 UTF-8 文本")?;
    ensure!(!value.chars().any(is_binary), "不能编辑二进制文件");
    Ok(value)
}

impl Format {
    pub fn decode(bytes: &[u8]) -> Result<(Self, String)> {
        let bom = bytes.starts_with(BOM);
        let value = validate(bytes)?;
        check_layout(value)?;
        let value = value.strip_prefix('\u{feff}').unwrap_or(value);
        let crlf = value.contains("\r\n");
        if crlf {
            ensure!(
                value.matches("\r\n").count() == value.matches('\n').count(),
                "不支持混合换行"
            );
        }
        let text = value.replace("\r\n", "\n");
        ensure!(!text.contains('\r'), "不支持单独的 CR 换行");
        Ok((Self { bom, crlf }, text))
    }

    pub fn encode(self, text: &Rope) -> Result<Vec<u8>> {
        let bytes = self.local_bytes(text);
        let value = std::str::from_utf8(&bytes)?;
        check_layout(value)?;
        ensure!(!value.chars().any(is_binary), "不能保存二进制内容");
        Ok(bytes)
    }

    pub fn local_bytes(self, text: &Rope) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(text.len());
        if self.bom {
            bytes.extend_from_slice(BOM);
        }
        // A Windows paste can contain CRLF even in an LF document.
        let mut after_cr = false;
        for byte in text.bytes() {
            if byte == b'\n' && after_cr {
                after_cr = false;
                continue;
            }
            after_cr = byte == b'\r';
            if after_cr || byte == b'\n' {
                if self.crlf {
                    bytes.push(b'\r');
                }
                bytes.push(b'\n');
            } else {
                bytes.push(byte);
            }
        }
        bytes
    }

    pub fn encoding(self) -> &'static str {
        if self.bom { "UTF-8 BOM" } else { "UTF-8" }
    }

    pub fn ending(self) -> &'static str {
        if self.crlf { "CRLF" } else { "LF" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_signature_and_last_line_across_rope_chunks() {
        for text in ["\u{feff}甲\r\n乙\r\n", "\n\t未换行", ""] {
            let original = text.repeat(1024);
            let (format, body) = Format::decode(original.as_bytes()).unwrap();
            assert_eq!(
                format.encode(&Rope::from(body.as_str())).unwrap(),
                original.as_bytes()
            );
        }
    }

    #[test]
    fn a_windows_paste_keeps_the_remote_line_ending() {
        let paste = Rope::from("one\r\ntwo\nthree\r\n");
        for value in ["one\ntwo\nthree\n", "one\r\ntwo\r\nthree\r\n"] {
            let (format, _) = Format::decode(value.as_bytes()).unwrap();
            assert_eq!(format.encode(&paste).unwrap(), value.as_bytes());
        }
    }

    #[test]
    fn small_files_can_still_exhaust_the_text_layout() {
        let boundary = "a".repeat(MAX_LINE);
        assert!(Format::decode(format!("{boundary}\r\n").as_bytes()).is_ok());
        assert!(Format::decode(format!("{boundary}a").as_bytes()).is_err());
        assert!(Format::decode("\n".repeat(MAX_ROWS + 1).as_bytes()).is_err());
    }

    #[test]
    fn refuses_lossy_conversion_and_counts_expanded_line_endings() {
        for bytes in [b"x\0".as_slice(), b"\xff", b"a\nb\r\n", b"a\rb"] {
            assert!(Format::decode(bytes).is_err());
        }
        let (format, _) = Format::decode(b"\r\n").unwrap();
        assert!(
            format
                .encode(&Rope::from(
                    format!("{}\n", "x".repeat(30))
                        .repeat(LIMIT / 32 + 1)
                        .as_str()
                ))
                .is_err()
        );
    }
}
