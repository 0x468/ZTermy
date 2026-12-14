use gpui_kit::component::{
    kbd::Kbd,
    menu::{PopupMenu, PopupMenuItem},
};

use super::super::Entry;
use super::*;
use crate::app::{
    handoff::{prepare_window, window_options},
    settings::preferences,
};

struct Editors<'a> {
    primary: Option<Program>,
    available: &'a [Program],
}

impl<'a> Editors<'a> {
    fn for_file(name: &SftpString, cx: &'a App) -> Self {
        let available = if windows_file_name(name).is_some() {
            available_editors(cx)
        } else {
            &[]
        };
        Self {
            primary: preferences(cx).editor.filter(|p| available.contains(p)),
            available,
        }
    }

    fn alternatives(&self) -> Vec<Option<Program>> {
        std::iter::once(None)
            .chain(self.available.iter().copied().map(Some))
            .filter(|&program| program != self.primary)
            .collect()
    }
}

fn editor_label(program: Option<Program>) -> &'static str {
    program.map_or("内置编辑器", Program::label)
}

impl Files {
    fn editor_source(
        &self,
        view: WeakEntity<Self>,
        entry: &Entry,
        location: Option<SourceLocation>,
    ) -> Option<Source> {
        if !entry.kind.is_file() || !self.can_write() {
            return None;
        }
        Some(Source {
            view,
            owner: self.owner.clone(),
            connection: self.connection.clone(),
            sftp: self.sftp.clone()?,
            runtime: self.runtime.clone(),
            host: self.host.clone(),
            name: display_path(&entry.name).into_owned().into(),
            path: self.path.join(&entry.name),
            location,
        })
    }

    fn edit_target(&self, cursor: usize) -> Option<usize> {
        let mut selected = self.navigation.marks.selected(Some(cursor));
        let index = selected.next()?;
        selected.next().is_none().then_some(index)
    }

    pub(in crate::app::files) fn edit_selection(
        &self,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.edit_target(self.entry_index(row))
            && let Some(source) = self.editor_source(cx.weak_entity(), &self.entries[index], None)
        {
            let editors = Editors::for_file(&self.entries[index].name, cx);
            source.edit_with(editors.primary, window, cx);
        }
    }

    pub(in crate::app::files) fn edit_created(
        &self,
        index: usize,
        snapshot: Option<Snapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(source) = self.editor_source(cx.weak_entity(), &self.entries[index], None) {
            source.open(snapshot.map_or(Open::BuiltIn, Open::Created), window, cx);
        }
    }

    pub(in crate::app::files) fn edit_entry(
        &self,
        index: usize,
        location: Option<SourceLocation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(source) = self.editor_source(cx.weak_entity(), &self.entries[index], location) {
            source.open(Open::BuiltIn, window, cx);
        }
    }
}

pub(in crate::app::files) fn menu(
    menu: PopupMenu,
    view: WeakEntity<Files>,
    index: usize,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(files) = view.upgrade() else {
        return menu;
    };
    let files = files.read(cx);
    let Some(entry) = files.entries.get(index) else {
        return menu;
    };
    let Some(source) = files.editor_source(view, entry, None) else {
        return menu;
    };
    let editors = Editors::for_file(&entry.name, cx);
    let primary = editors.primary;
    let label = editor_label(primary);
    let single = files.edit_target(index) == Some(index);
    let target = source.clone();
    let menu = menu.item(
        PopupMenuItem::element(move |_, _| {
            h_flex()
                .flex_1()
                .justify_between()
                .gap_3()
                .child(label)
                .children(single.then(|| Kbd::label("F4").p_0().bg(transparent_white())))
        })
        .accessibility_label(label)
        .on_click(move |_, window, cx| target.edit_with(primary, window, cx)),
    );
    if !editors.available.is_empty() {
        let choices = editors.alternatives();
        return menu.submenu("打开方式", window, cx, move |mut menu, _, _| {
            for &program in &choices {
                let source = source.clone();
                menu = menu.item(PopupMenuItem::new(editor_label(program)).on_click(
                    move |_, window, cx| {
                        source.edit_with(program, window, cx);
                    },
                ));
            }
            menu
        });
    }
    menu
}

impl Source {
    fn edit_with(&self, program: Option<Program>, window: &mut Window, cx: &mut App) {
        self.open(program.map_or(Open::BuiltIn, Open::External), window, cx);
    }

    fn open(&self, open: Open, window: &mut Window, cx: &mut App) {
        let source = self.clone();
        let options = window_options(WindowBounds::centered(None, size(px(860.), px(610.)), cx));
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            prepare_window(window, cx);
            cx.new(|cx| RemoteEditor::new(source, open, window, cx))
        });
        window
            .spawn(cx, async move |cx| {
                if let Err(error) = opening.await {
                    let _ = cx.update(|window, cx| {
                        window.push_notification(format!("打开窗口失败 · {error}"), cx);
                    });
                }
            })
            .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Editors, Program, Programs, TestAppContext};
    use crate::app::settings::Preferences;

    #[gpui_kit::test]
    fn f4_and_open_with_follow_the_installed_editors_and_the_remote_name(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let name = "远端.log".into();
            cx.set_global(Preferences {
                editor: Some(Program::Code),
                ..Preferences::default()
            });
            cx.set_global(Programs(vec![Program::Notepad]));
            let editors = Editors::for_file(&name, cx);
            assert_eq!(editors.primary, None);
            assert_eq!(editors.alternatives(), [Some(Program::Notepad)]);

            cx.set_global(Programs(vec![Program::Notepad, Program::Code]));
            let editors = Editors::for_file(&name, cx);
            assert_eq!(editors.primary, Some(Program::Code));
            assert_eq!(editors.alternatives(), [None, Some(Program::Notepad)]);

            for name in ["NUL.txt".into(), b"x\xff".as_slice().into()] {
                let editors = Editors::for_file(&name, cx);
                assert_eq!(editors.primary, None);
                assert!(editors.alternatives().is_empty());
            }
        });
    }
}
