use gpui_kit::{ClipboardEntry, ClipboardItem, Context};
use std::path::Path;

use super::{
    Shell, Terminal,
    image_paste::{clipboard_image, shell_path},
};

impl Terminal {
    pub(super) fn paste_clipboard(&mut self, item: ClipboardItem, cx: &mut Context<Self>) {
        // GPUI's text fallback concatenates CF_HDROP paths without separators.
        if let Some(text) = item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::String(value) if !value.text.is_empty() => Some(&value.text),
            _ => None,
        }) {
            self.paste_text(text, cx);
            return;
        }
        let mut arguments = String::new();
        for entry in item.entries() {
            if let ClipboardEntry::ExternalPaths(paths) = entry {
                for path in &paths.0 {
                    if !arguments.is_empty() {
                        arguments.push(' ');
                    }
                    arguments.push_str(&file_argument(path, self.local_shell));
                }
            }
        }
        if !arguments.is_empty() {
            self.paste_text(&arguments, cx);
        } else if let Some(image) = clipboard_image(item) {
            self.paste_image(image, cx);
        }
    }
}

fn file_argument(path: &Path, shell: Option<Shell>) -> String {
    let path = path.to_string_lossy();
    match shell {
        Some(Shell::Cmd) => format!("\"{path}\""),
        Some(Shell::Pwsh) => {
            // PowerShell also treats typographic single quotes as delimiters.
            let mut argument = String::with_capacity(path.len() + 2);
            argument.push('\'');
            for c in path.chars() {
                if matches!(c, '\'' | '‘'..='‛') {
                    argument.push(c);
                }
                argument.push(c);
            }
            argument.push('\'');
            argument
        }
        Some(Shell::Wsl) => {
            let bytes = path.as_bytes();
            if let [drive, b':', b'\\' | b'/', ..] = bytes
                && drive.is_ascii_alphabetic()
            {
                let drive = char::from(drive.to_ascii_lowercase());
                return shell_path(&format!("/mnt/{drive}/{}", path[3..].replace('\\', "/")));
            }
            shell_path(&path)
        }
        None => shell_path(&path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_paths_keep_shell_argument_boundaries() {
        let path = Path::new(r"D:\a b\O'Brien.txt");
        assert_eq!(
            file_argument(path, Some(Shell::Cmd)),
            r#""D:\a b\O'Brien.txt""#
        );
        assert_eq!(
            file_argument(path, Some(Shell::Pwsh)),
            r"'D:\a b\O''Brien.txt'"
        );
        assert_eq!(
            file_argument(path, Some(Shell::Wsl)),
            r"'/mnt/d/a b/O'\''Brien.txt'"
        );
        assert_eq!(file_argument(path, None), r"'D:\a b\O'\''Brien.txt'");
    }
}
