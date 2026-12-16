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

struct Editors {
    primary: Option<Program>,
    available: Vec<Program>,
    external: bool,
}

impl Editors {
    fn for_file(name: &SftpString, cx: &App) -> Self {
        let external = windows_file_name(name).is_some();
        let available: Vec<_> = available_editors(cx).filter(|_| external).collect();
        Self {
            primary: preferences(cx).editor.filter(|p| available.contains(p)),
            available,
            external,
        }
    }

    fn alternatives(&self) -> Vec<Option<Program>> {
        std::iter::once(None)
            .chain(self.available.iter().copied().map(Some))
            .filter(|&program| program != self.primary)
            .collect()
    }
}

fn editor_label(program: Option<Program>, cx: &App) -> SharedString {
    if program == Some(Program::Custom)
        && let Some(stem) = preferences(cx)
            .custom_editor
            .as_ref()
            .and_then(|p| p.file_stem())
    {
        return stem.to_string_lossy().into_owned().into();
    }
    program.map_or("内置编辑器", Program::label).into()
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
            source.open(Open::Created(snapshot), window, cx);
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
    let label = editor_label(primary, cx);
    let accessible = label.clone();
    let single = files.edit_target(index) == Some(index);
    let target = source.clone();
    let menu = menu.item(
        PopupMenuItem::element(move |_, _| {
            h_flex()
                .flex_1()
                .justify_between()
                .gap_3()
                .child(label.clone())
                .children(single.then(|| Kbd::label("F4").p_0().bg(transparent_white())))
        })
        .accessibility_label(accessible)
        .on_click(move |_, window, cx| target.edit_with(primary, window, cx)),
    );
    if editors.external {
        let choices = editors.alternatives();
        return menu.submenu("打开方式", window, cx, move |mut menu, _, cx| {
            for &program in &choices {
                let source = source.clone();
                menu = menu.item(PopupMenuItem::new(editor_label(program, cx)).on_click(
                    move |_, window, cx| {
                        source.edit_with(program, window, cx);
                    },
                ));
            }
            if !choices.is_empty() {
                menu = menu.separator();
            }
            let source = source.clone();
            menu.item(
                PopupMenuItem::new("选择其他程序…").on_click(move |_, window, cx| {
                    let source = source.clone();
                    crate::app::settings::choose_editor(window, cx, move |path, window, cx| {
                        source.external(Program::Custom, Some(path), window, cx);
                    });
                }),
            )
        });
    }
    menu
}

impl Source {
    fn edit_with(&self, program: Option<Program>, window: &mut Window, cx: &mut App) {
        if let Some(program) = program {
            self.external(program, preferences(cx).custom_editor.clone(), window, cx);
        } else {
            self.open(Open::BuiltIn, window, cx);
        }
    }

    fn open(&self, open: Open, window: &mut Window, cx: &mut App) {
        let existing = cx.update_global::<BuiltInEditors, _>(|editors, cx| {
            editors.find(self, matches!(open, Open::Created(_)), cx)
        });
        if let Some(editor) = existing {
            editor.update(cx, |editor, cx| editor.return_to(self.location, cx));
            return;
        }

        // Register before Kit queues native window creation so a second open
        // can already redirect the pending diagnostic.
        let editor = cx.new(|cx| RemoteEditor::new(self.clone(), cx));
        cx.global_mut::<BuiltInEditors>().0.push(editor.downgrade());
        let options = window_options(WindowBounds::centered(None, size(px(860.), px(610.)), cx));
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            prepare_window(window, cx);
            editor.update(cx, |editor, cx| editor.attach(open, window, cx));
            editor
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

impl BuiltInEditors {
    fn find(&mut self, source: &Source, created: bool, cx: &App) -> Option<Entity<RemoteEditor>> {
        let mut found = None;
        self.0.retain(|weak| {
            let Some(editor) = weak.upgrade() else {
                return false;
            };
            let current = &editor.read(cx).source;
            if !Arc::ptr_eq(&current.sftp, &source.sftp) || current.path != source.path {
                return true;
            }
            // An exclusively created file replaces the lookup, never the old draft.
            if created {
                return false;
            }
            found = Some(editor);
            true
        });
        found
    }
}

impl RemoteEditor {
    fn return_to(&mut self, location: Option<SourceLocation>, cx: &mut Context<Self>) {
        let Some(handle) = self.window else {
            self.source.location = location.or(self.source.location);
            return;
        };
        let _ = handle.update(cx, |_, window, cx| {
            window.activate_window();
            if window.has_active_dialog(cx) {
                return;
            }
            if let Some(Operation::Save { close }) = &mut self.busy {
                *close = false;
            }
            if let Some(location) = location {
                self.source.location = Some(location);
                if self.busy != Some(Operation::Load) {
                    self.focus_draft(window, cx);
                }
            }
        });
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
