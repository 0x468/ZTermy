use gpui_kit::component::{
    kbd::Kbd,
    menu::{PopupMenu, PopupMenuItem},
};

use super::super::Entry;
use super::*;
use crate::app::handoff::{prepare_window, window_options};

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

    pub(in crate::app::files) fn edit_selection(
        &self,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut selected = self.navigation.marks.selected(Some(self.entry_index(row)));
        if let (Some(index), None) = (selected.next(), selected.next()) {
            self.edit_entry(index, None, window, cx);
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
    let local = windows_file_name(&entry.name).is_some();
    let single = files.navigation.marks.len() <= 1;
    let internal = source.clone();
    let menu = menu.item(
        PopupMenuItem::element(move |_, _| {
            h_flex()
                .flex_1()
                .justify_between()
                .gap_3()
                .child("内置编辑器")
                .children(single.then(|| Kbd::label("F4").p_0().bg(transparent_white())))
        })
        .accessibility_label("内置编辑器")
        .on_click(move |_, window, cx| internal.open(Open::BuiltIn, window, cx)),
    );
    if local
        && let Some(programs) = cx.try_global::<Programs>()
        && !programs.0.is_empty()
    {
        let choices = programs.0.clone();
        return menu.submenu("打开方式", window, cx, move |mut menu, _, _| {
            for &program in &choices {
                let source = source.clone();
                menu = menu.item(PopupMenuItem::new(program.label()).on_click(
                    move |_, window, cx| {
                        source.open(Open::External(program), window, cx);
                    },
                ));
            }
            menu
        });
    }
    menu
}

impl Source {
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
