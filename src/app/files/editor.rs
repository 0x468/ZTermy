mod close;
mod external;
mod local;
mod location;
mod navigation;
mod save;
#[cfg(test)]
mod tests;
mod text;
mod view;

use std::sync::Arc;

use anyhow::Result;
use gpui_kit::{
    component::{
        WindowExt, h_flex,
        input::{EditorState, InputEvent, Rope},
        kbd::Kbd,
        menu::{PopupMenu, PopupMenuItem},
    },
    *,
};
use russh_sftp::{client::SftpSession, protocol::SftpString};
use tokio::runtime::Handle;
use ztermy::ssh::{
    Connection,
    edit::{self, Snapshot},
    transfer::UnconfirmedUpload,
};
use ztermy::terminal::path::SourceLocation;

use super::{
    FileWindow, Files,
    directory::{Entry, display_path},
    job::windows_file_name,
};
use crate::app::handoff::{prepare_window, window_options};
use external::{CopyFile, Program};
use local::Local;
use text::Format;

actions!(remote_editor, [SaveRemote, CloseRemote, GoToLine]);

struct Programs(Vec<Program>);
impl Global for Programs {}

pub(super) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-g", GoToLine, Some("RemoteEditor")),
        KeyBinding::new("ctrl-s", SaveRemote, Some("RemoteEditor")),
        KeyBinding::new("ctrl-w", CloseRemote, Some("RemoteEditor")),
    ]);
    let available = cx.background_spawn(async {
        Programs(
            [Program::Notepad, Program::Code]
                .into_iter()
                .filter(|p| p.available())
                .collect(),
        )
    });
    cx.spawn(async move |cx| {
        let programs = available.await;
        cx.update(|cx| cx.set_global(programs));
    })
    .detach();
}

#[derive(Clone)]
struct Source {
    view: WeakEntity<Files>,
    owner: FileWindow,
    connection: Arc<Connection>,
    sftp: Arc<SftpSession>,
    runtime: Handle,
    host: SharedString,
    name: SharedString,
    path: SftpString,
    location: Option<SourceLocation>,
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

    pub(super) fn edit_selection(&self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let mut selected = self.navigation.marks.selected(Some(self.entry_index(row)));
        if let (Some(index), None) = (selected.next(), selected.next()) {
            self.edit_entry(index, None, window, cx);
        }
    }

    pub(super) fn edit_entry(
        &self,
        index: usize,
        location: Option<SourceLocation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(source) = self.editor_source(cx.weak_entity(), &self.entries[index], location) {
            source.open(None, window, cx);
        }
    }
}

pub(super) fn menu(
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
        .on_click(move |_, window, cx| internal.open(None, window, cx)),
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
                        source.open(Some(program), window, cx);
                    },
                ));
            }
            menu
        });
    }
    menu
}

impl Source {
    fn open(&self, program: Option<Program>, window: &mut Window, cx: &mut App) {
        let source = self.clone();
        let options = window_options(WindowBounds::centered(None, size(px(860.), px(610.)), cx));
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            prepare_window(window, cx);
            cx.new(|cx| RemoteEditor::new(source, program, window, cx))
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

struct Draft {
    base: Arc<Snapshot>,
    input: Entity<EditorState>,
    clean: Rope,
    position: Entity<navigation::Position>,
    format: Format,
    dirty: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Load,
    Launch,
    Save,
    Export,
    Cleanup,
}

impl Operation {
    fn label(self) -> &'static str {
        match self {
            Self::Load => "正在读取…",
            Self::Launch => "正在打开…",
            Self::Save => "正在保存…",
            Self::Export => "正在另存…",
            Self::Cleanup => "正在清理…",
        }
    }
}

struct RemoteEditor {
    source: Source,
    focus: FocusHandle,
    draft: Option<Draft>,
    program: Option<Program>,
    local: Option<Local>,
    busy: Option<Operation>,
    staging: Option<UnconfirmedUpload>,
    error: Option<SharedString>,
}

impl RemoteEditor {
    fn new(
        source: Source,
        program: Option<Program>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let owner = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            owner
                .update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true)
        });
        let mut editor = Self {
            source,
            program,
            focus: cx.focus_handle(),
            draft: None,
            local: None,
            busy: None,
            staging: None,
            error: None,
        };
        editor.focus.focus(window, cx);
        editor.title(window);
        editor.load(window, cx);
        editor
    }

    fn dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| draft.dirty)
    }

    fn title(&self, window: &mut Window) {
        let mark = if self.dirty() { "● " } else { "" };
        window.set_window_title(&format!("{mark}{} — ztermy", self.source.name));
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = Some(Operation::Load);
        self.staging = None;
        self.error = None;
        cx.notify();
        let sftp = self.source.sftp.clone();
        let path = self.source.path.clone();
        let read = self.source.runtime.spawn(async move {
            let snapshot = edit::read(&sftp, &path).await?;
            let (format, value) = Format::decode(&snapshot.bytes)?;
            Ok::<_, anyhow::Error>((Arc::new(snapshot), format, value))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = read
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = view.update_in(cx, |editor, window, cx| {
                editor.busy = None;
                match result {
                    Ok((base, format, text)) => {
                        let input =
                            view::new_input(text, editor.source.location.take(), window, cx);
                        if editor.program.is_none() {
                            cx.subscribe_in(
                                &input,
                                window,
                                |editor, state, event: &InputEvent, window, cx| {
                                    if matches!(event, InputEvent::Change) {
                                        let current = state.read(cx).text().clone();
                                        editor.changed(&current, window, cx);
                                    }
                                },
                            )
                            .detach();
                        }
                        let position = navigation::Position::track(&input, window, cx);
                        let clean = input.read(cx).text().clone();
                        editor.draft = Some(Draft {
                            base: base.clone(),
                            input,
                            clean,
                            position,
                            format,
                            dirty: false,
                        });
                        editor.title(window);
                        if let Some(program) = editor.program {
                            editor.launch(program, base, window, cx);
                        }
                    }
                    Err(error) => editor.failure(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn changed(&mut self, text: &Rope, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.draft.as_mut().unwrap();
        let dirty = &draft.clean != text;
        if draft.dirty != dirty {
            draft.dirty = dirty;
            self.title(window);
            cx.notify();
        }
    }

    fn failure(&mut self, error: anyhow::Error) {
        self.error = Some(match error.downcast::<UnconfirmedUpload>() {
            Ok(staging) => {
                self.staging = Some(staging);
                "保存结果未确认，请核对远端暂存文件".into()
            }
            Err(error) => error.to_string().into(),
        });
    }
}
