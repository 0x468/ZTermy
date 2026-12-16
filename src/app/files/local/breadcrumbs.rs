use std::{ffi::OsString, fs, path::PathBuf};

use gpui_kit::{
    component::{
        Disableable, IconName, Side, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    *,
};

use super::LocalFiles;
use crate::app::{
    dialog::dismiss_on_resize,
    files::{
        breadcrumbs::{Bar, Browser, Location},
        sort,
    },
};

impl Location for PathBuf {
    type Name = OsString;

    fn compare_names(a: &OsString, b: &OsString) -> std::cmp::Ordering {
        sort::compare_names(a.as_encoded_bytes(), b.as_encoded_bytes())
    }

    fn parents(&self) -> impl Iterator<Item = Self> {
        self.ancestors().skip(1).map(Self::from)
    }

    fn child(&self, name: &OsString) -> Self {
        self.join(name)
    }

    fn toward(&self, descendant: &Self) -> Option<OsString> {
        descendant
            .strip_prefix(self)
            .ok()?
            .iter()
            .next()
            .map(OsString::from)
    }

    fn label(&self) -> SharedString {
        self.file_name()
            .unwrap_or(self.as_os_str())
            .to_string_lossy()
            .into_owned()
            .into()
    }

    fn full(&self) -> SharedString {
        self.to_string_lossy().into_owned().into()
    }
}

impl Browser for LocalFiles {
    type Path = PathBuf;

    fn set_width(&mut self, width: Pixels) {
        self.address_width = width;
    }

    fn open_ancestor(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.panel, cx);
        self.load(Some(path), window, cx);
    }

    fn edit_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(window, cx);
    }

    fn directories(&self) -> impl Iterator<Item = &OsString> {
        self.entries
            .iter()
            .take_while(|entry| entry.size.is_none())
            .map(|entry| &entry.name)
    }

    fn read_folders(
        _: &Entity<Self>,
        parent: PathBuf,
        cx: &mut Context<PopupMenu>,
    ) -> impl Future<Output = anyhow::Result<Vec<OsString>>> + 'static {
        cx.background_executor().spawn(async move {
            let mut names = Vec::new();
            for entry in fs::read_dir(parent)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    names.push(entry.file_name());
                }
            }
            names.sort_unstable_by(PathBuf::compare_names);
            Ok(names)
        })
    }
}

impl LocalFiles {
    fn drives(&self, restore: FocusHandle, cx: &Context<Self>) -> AnyElement {
        let button = Button::new("local-drives")
            .small()
            .ghost()
            .icon(IconName::HardDrive)
            .accessibility_label("切换驱动器")
            .tooltip("切换驱动器");
        if self.pending.is_some() {
            return button.disabled(true).into_any_element();
        }
        let owner = cx.weak_entity();
        let root = self
            .path
            .as_ref()
            .and_then(|path| path.ancestors().last())
            .map(PathBuf::from);
        button
            .dropdown_menu(move |menu, window, cx| {
                dismiss_on_resize(restore.clone(), window, cx);
                let mut menu = menu
                    .accessibility_label("驱动器")
                    .scrollable(true)
                    .check_side(Side::Right)
                    .min_w(px(128.));
                let drives = match winsafe::GetLogicalDriveStrings() {
                    Ok(drives) => drives,
                    Err(error) => {
                        return menu.item(PopupMenuItem::new(error.to_string()).disabled(true));
                    }
                };
                for drive in drives {
                    let owner = owner.clone();
                    let path = PathBuf::from(&drive);
                    let current = root
                        .as_ref()
                        .is_some_and(|r| r.as_os_str().eq_ignore_ascii_case(&drive));
                    menu = menu.item(
                        PopupMenuItem::new(drive)
                            .icon(IconName::HardDrive)
                            .checked(current)
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |files, cx| {
                                    files.open_ancestor(path.clone(), window, cx);
                                });
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    pub(super) fn breadcrumbs(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let empty = PathBuf::new();
        let path = self.path.as_ref().unwrap_or(&empty);
        let restore = if self.selected_row().is_some() {
            &self.row
        } else {
            &self.location
        };
        let bar = Bar {
            path,
            width: self.address_width,
            focus: &self.location,
            restore,
            busy: self.directory().is_none(),
            editable: self.pending.is_none(),
            edit_label: format!("本机目录 · {}", path.display()).into(),
            description: "本机路径".into(),
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(self.drives(restore.clone(), cx))
            .child(bar.render(window, cx).flex_1())
    }
}

#[cfg(test)]
mod tests {
    use super::{Location, PathBuf};

    #[test]
    fn ancestors_stop_at_the_drive_or_share_and_keep_repeated_names_distinct() {
        for root in [r"D:\", r"\\host\share\"] {
            let root = PathBuf::from(root);
            let parent = root.join("build_tree");
            let path = parent.join("build_tree");
            assert_eq!(
                path.parents().collect::<Vec<_>>(),
                [parent.clone(), root.clone()]
            );
            assert_eq!(root.child(&root.toward(&path).unwrap()), parent);
            assert!(root.parents().next().is_none());
        }
    }
}
