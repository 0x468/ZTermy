use gpui_kit::{
    component::menu::{ContextMenuExt, PopupMenuItem},
    *,
};

use super::LocalFiles;
use crate::app::dialog::dismiss_on_resize;

impl LocalFiles {
    pub(super) fn row_menu(
        &self,
        line: Stateful<Div>,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.directory().is_none() {
            return line.into_any_element();
        }
        let owner = cx.weak_entity();
        line.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |files, _, window, cx| {
                if !files.marks.contains(index) {
                    files.marks.clear();
                }
                files.selected = Some(index);
                window.focus(&files.row, cx);
                cx.notify();
            }),
        )
        .context_menu(move |mut menu, window, cx| {
            let Some(view) = owner.upgrade() else {
                return menu;
            };
            let files = view.read(cx);
            let Some(base) = files.directory() else {
                return menu;
            };
            let Some(entry) = files.entries.get(index) else {
                return menu;
            };
            let names = files.dragged_names(index);
            let paths: Vec<_> = names.iter().map(|name| base.join(name)).collect();
            if names.len() == 1 {
                let path = paths[0].clone();
                if entry.size.is_none() {
                    let folder = path.clone();
                    let owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new("打开文件夹").on_click(
                        move |_, window, cx| {
                            let _ = owner.update(cx, |files, cx| {
                                files.load(Some(folder.clone()), window, cx)
                            });
                        },
                    ));
                }
                menu = menu.item(PopupMenuItem::new("在资源管理器中显示").on_click(
                    move |_, _, cx| {
                        cx.reveal_path(&path);
                    },
                ));
            }
            if files.can_upload() {
                let owner = owner.clone();
                let upload = paths.clone();
                menu = menu.item(PopupMenuItem::new("上传到远端").on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |_, cx| cx.emit(super::Upload(upload.clone())));
                }));
            }
            dismiss_on_resize(files.row.clone(), window, cx);
            let copy = |label, text: String| {
                PopupMenuItem::new(label).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                })
            };
            let owner = owner.clone();
            menu.separator()
                .item(copy(
                    "复制路径",
                    paths
                        .iter()
                        .map(|p| p.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("\r\n"),
                ))
                .item(copy(
                    "复制名称",
                    names
                        .iter()
                        .map(|n| n.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("\r\n"),
                ))
                .separator()
                .item(PopupMenuItem::new("刷新").on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |files, cx| files.refresh(window, cx));
                }))
        })
        .occlude(true)
        .into_any_element()
    }
}
