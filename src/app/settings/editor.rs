use std::path::{Path, PathBuf};

use gpui_kit::{
    assets::IconName,
    component::{Sizable, button::Button},
    *,
};

use super::{Preferences, SavedConnections, change, theme};
use crate::app::files::Program;

pub(in crate::app) fn choose_editor(
    window: &mut Window,
    cx: &mut App,
    selected: impl FnOnce(PathBuf, &mut Window, &mut App) + 'static,
) {
    let picker = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("选择编辑器".into()),
    });
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            if let Some(path) = paths.into_iter().next() {
                let _ = cx.update(|window, cx| {
                    if path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                    {
                        selected(path, window, cx);
                    } else {
                        theme::warn::<Preferences>("请选择 .exe 程序", window, cx);
                    }
                });
            }
        })
        .detach();
}

pub(super) fn picker(
    width: Pixels,
    path: Option<&Path>,
    saved: &Entity<SavedConnections>,
) -> AnyElement {
    let saved = saved.clone();
    let browse = Button::new("choose-editor")
        .small()
        .icon(IconName::Folder)
        .on_click(move |_, window, cx| {
            let saved = saved.clone();
            choose_editor(window, cx, move |path, window, cx| {
                change(&saved, window, cx, |prefs| {
                    prefs.custom_editor = Some(path);
                    prefs.editor = Some(Program::Custom);
                });
            });
        });
    let Some(path) = path else {
        return browse.w(width).label("选择程序…").into_any_element();
    };
    div()
        .w(width)
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .id("custom-editor-path")
                .flex_1()
                .min_w_0()
                .whitespace_nowrap()
                .text_ellipsis_middle()
                .child(
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                )
                .tooltip(theme::text_tooltip(
                    path.to_string_lossy().into_owned().into(),
                )),
        )
        .child(browse.accessibility_label("更换程序…").tooltip("更换程序…"))
        .into_any_element()
}
