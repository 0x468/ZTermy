use gpui_kit::{
    App, Hsla, Styled,
    assets::IconName,
    component::{ActiveTheme, Icon, Sizable},
};

pub(super) fn folder(cx: &App) -> Icon {
    tinted(IconName::Folder, cx.theme().blue, cx)
}

pub(super) fn link(cx: &App) -> Icon {
    tinted(IconName::ExternalLink, cx.theme().cyan, cx)
}

pub(super) fn file(name: &str, cx: &App) -> Icon {
    let theme = cx.theme();
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    let has = |extensions: &[&str]| extensions.iter().any(|s| ext.eq_ignore_ascii_case(s));
    let (icon, tint) = if has(&["toml", "json", "yaml", "yml", "ini", "conf", "cfg", "env"])
        || name.starts_with(".env.")
    {
        (IconName::FileCog, theme.cyan)
    } else if has(&["sh", "bash", "zsh", "fish", "cmd", "bat", "ps1"]) {
        (IconName::FileTerminal, theme.primary)
    } else if has(&[
        "rs", "py", "go", "js", "ts", "jsx", "tsx", "html", "css", "c", "h", "cpp", "java", "php",
        "sql", "lua",
    ]) || matches!(name, "Dockerfile" | "Makefile")
    {
        (IconName::FileCode, theme.primary)
    } else if has(&["zip", "tar", "gz", "tgz", "bz2", "xz", "zst", "7z", "rar"]) {
        (IconName::FileArchive, theme.yellow)
    } else if has(&[
        "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "ico", "avif",
    ]) {
        (IconName::FileImage, theme.magenta)
    } else if has(&["pem", "pub", "key", "ppk", "crt"])
        || matches!(name, "authorized_keys" | "id_ed25519" | "id_rsa")
    {
        (IconName::FileKey, theme.yellow)
    } else {
        let icon = if has(&["txt", "log", "md", "csv"]) || matches!(name, "README" | "LICENSE") {
            IconName::FileText
        } else {
            IconName::File
        };
        return Icon::new(icon).small().text_color(theme.muted_foreground);
    };
    tinted(icon, tint, cx)
}

fn tinted(icon: IconName, tint: Hsla, cx: &App) -> Icon {
    // Keep the lightness of secondary text as the workspace changes theme.
    let color = Hsla {
        h: tint.h,
        s: tint.s * 0.65,
        ..cx.theme().muted_foreground
    };
    Icon::new(icon).small().text_color(color)
}
