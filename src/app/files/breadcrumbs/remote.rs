use gpui_kit::{component::menu::PopupMenu, *};
use russh_sftp::protocol::SftpString;

use super::{Bar, Browser, Location};
use crate::app::files::{
    Files,
    directory::{Target, child_toward, display_bytes, display_path},
    sort,
};

// Each destination is a prefix of the server's canonical path. Display text may be lossy.
fn ancestors(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    path.iter()
        .enumerate()
        .rev()
        .filter(move |&(i, b)| *b == b'/' && i + 1 < path.len())
        .map(|(i, _)| &path[..i.max(1)])
}

fn folder_name(path: &[u8]) -> SharedString {
    let leaf = path.rsplit(|&b| b == b'/').find(|part| !part.is_empty());
    display_bytes(leaf.unwrap_or(b"/")).into_owned().into()
}

impl Location for SftpString {
    type Name = Self;

    fn compare_names(a: &Self, b: &Self) -> std::cmp::Ordering {
        sort::compare_names(a.as_bytes(), b.as_bytes())
    }

    fn parents(&self) -> impl Iterator<Item = Self> {
        ancestors(self.as_bytes()).map(Self::from)
    }

    fn child(&self, name: &Self) -> Self {
        self.join(name)
    }

    fn toward(&self, descendant: &Self) -> Option<Self> {
        child_toward(self.as_bytes(), descendant.as_bytes()).map(Self::from)
    }

    fn label(&self) -> SharedString {
        folder_name(self.as_bytes())
    }

    fn full(&self) -> SharedString {
        display_path(self).into_owned().into()
    }
}

impl Browser for Files {
    type Path = SftpString;

    fn set_width(&mut self, width: Pixels) {
        self.navigation.address_width = width;
    }

    fn open_ancestor(&mut self, path: SftpString, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.navigation.panel, cx);
        self.open_target(Target::Directory(path), window, cx);
    }

    fn edit_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_address(window, cx);
    }

    fn directories(&self) -> impl Iterator<Item = &SftpString> {
        // All sort orders keep directories first, independent of the filter.
        self.entries
            .iter()
            .take_while(|entry| entry.kind.is_dir())
            .map(|entry| &entry.name)
    }

    fn read_folders(
        owner: &Entity<Self>,
        parent: SftpString,
        cx: &mut Context<PopupMenu>,
    ) -> impl Future<Output = anyhow::Result<Vec<SftpString>>> + 'static {
        let files = owner.read(cx);
        let session = files.sftp.clone().unwrap();
        let job = files.runtime.spawn(async move {
            let mut names: Vec<_> = session
                .read_dir(parent)
                .await?
                .filter(|entry| entry.file_type().is_dir())
                .map(|entry| entry.file_name())
                .collect();
            names.sort_unstable_by(SftpString::compare_names);
            Ok::<_, anyhow::Error>(names)
        });
        let read = job.abort_handle();
        cx.on_release(move |_, _| read.abort()).detach();
        async { job.await? }
    }
}

impl Files {
    pub(in crate::app::files) fn breadcrumbs(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let nav = &self.navigation;
        Bar {
            path: &self.path,
            width: nav.address_width,
            focus: &nav.location,
            restore: if self.selected_row().is_some() {
                &nav.row
            } else {
                &nav.location
            },
            busy: self.busy() || self.sftp.is_none(),
            editable: self.can_edit_address(),
            edit_label: "编辑远端路径".into(),
            description: format!("远端目录 · {}", display_path(&self.path)).into(),
        }
        .render(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::ancestors;
    use crate::app::files::directory::child_toward;

    #[test]
    fn jumping_across_repeated_names_preserves_the_original_directory_bytes() {
        let path = b"/logs/\xff/logs/daily";
        let targets: Vec<_> = ancestors(path).collect();
        assert_eq!(
            targets,
            [b"/logs/\xff/logs".as_slice(), b"/logs/\xff", b"/logs", b"/"]
        );
        assert_eq!(child_toward(targets[2], path), Some(b"\xff".as_slice()));
        assert_eq!(child_toward(b"/", path), Some(b"logs".as_slice()));
        assert_eq!(child_toward(b"/log", path), None);
        assert_eq!(ancestors(b"/").next(), None);
    }
}
