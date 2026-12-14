mod close;
mod external;
mod local;
mod location;
mod navigation;
mod open;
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

use super::{FileWindow, Files, directory::display_path, job::windows_file_name};
use external::CopyFile;
pub(in crate::app) use external::Program;
use local::Local;
pub(super) use open::menu;
use text::Format;

actions!(remote_editor, [SaveRemote, CloseRemote, GoToLine]);

struct Programs(Vec<Program>);
impl Global for Programs {}

pub(in crate::app) fn available_editors(cx: &App) -> &[Program] {
    cx.try_global::<Programs>().map_or(&[], |list| &list.0)
}

pub(super) fn init(cx: &mut App) {
    cx.set_global(BuiltInEditors(Vec::new()));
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
        cx.update(|cx| {
            cx.set_global(programs);
            cx.refresh_windows();
        });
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

enum Open {
    BuiltIn,
    Created(Option<Snapshot>),
    External(Program),
}

struct BuiltInEditors(Vec<WeakEntity<RemoteEditor>>);
impl Global for BuiltInEditors {}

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
    Save { close: bool },
    Export,
    Cleanup,
}

impl Operation {
    fn label(self) -> &'static str {
        match self {
            Self::Load => "正在读取…",
            Self::Launch => "正在打开…",
            Self::Save { .. } => "正在保存…",
            Self::Export => "正在另存…",
            Self::Cleanup => "正在清理…",
        }
    }
}

struct RemoteEditor {
    source: Source,
    window: Option<AnyWindowHandle>,
    focus: FocusHandle,
    draft: Option<Draft>,
    program: Option<Program>,
    local: Option<Local>,
    busy: Option<Operation>,
    staging: Option<UnconfirmedUpload>,
    error: Option<SharedString>,
}

impl RemoteEditor {
    fn new(source: Source, cx: &mut Context<Self>) -> Self {
        Self {
            source,
            window: None,
            program: None,
            focus: cx.focus_handle(),
            draft: None,
            local: None,
            busy: None,
            staging: None,
            error: None,
        }
    }

    fn attach(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        self.window = Some(window.window_handle());
        let owner = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            owner
                .update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true)
        });
        self.title(window);
        match open {
            Open::BuiltIn | Open::Created(None) => self.load(window, cx),
            Open::Created(Some(base)) => {
                self.show_draft(Arc::new(base), Format::default(), String::new(), window, cx)
            }
            Open::External(program) => {
                self.program = Some(program);
                self.load(window, cx);
            }
        }
    }

    fn dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| draft.dirty)
    }

    fn title(&self, window: &mut Window) {
        let mark = if self.dirty() { "● " } else { "" };
        window.set_window_title(&format!("{mark}{} — ztermy", self.source.name));
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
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
                    Ok((base, format, text)) => editor.show_draft(base, format, text, window, cx),
                    Err(error) => {
                        editor.failure(error);
                        editor.focus_draft(window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn focus_draft(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(draft) = &self.draft {
            view::focus_input(&draft.input, self.source.location.take(), window, cx);
        }
    }

    fn show_draft(
        &mut self,
        base: Arc<Snapshot>,
        format: Format,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = view::new_input(text, self.source.location.take(), window, cx);
        if self.program.is_none() {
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
        self.draft = Some(Draft {
            base: base.clone(),
            input,
            clean,
            position,
            format,
            dirty: false,
        });
        self.title(window);
        if let Some(program) = self.program {
            self.launch(program, base, window, cx);
        }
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
