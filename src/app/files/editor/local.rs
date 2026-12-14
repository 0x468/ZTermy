use super::*;
use tempfile::TempDir;

pub(super) struct Local {
    directory: TempDir,
    pub copy: Arc<CopyFile>,
    pub revision: u64,
    pub pending: Option<Arc<Vec<u8>>>,
    pub issue: Option<SharedString>,
    _watch: Task<()>,
}

impl RemoteEditor {
    pub(super) fn launch(
        &mut self,
        program: Program,
        base: Arc<Snapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = Some(Operation::Launch);
        let name = self.source.name.clone();
        let open = cx.background_spawn(async move { CopyFile::open(program, &name, &base.bytes) });
        cx.spawn_in(window, async move |view, cx| {
            let result = open.await;
            let _ = view.update_in(cx, |editor, window, cx| {
                editor.busy = None;
                match result {
                    Ok((directory, copy)) => editor.watch(directory, copy, window, cx),
                    Err(error) => editor.failure(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn watch(
        &mut self,
        directory: TempDir,
        copy: CopyFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut watcher = copy.watcher();
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        self.source.runtime.spawn(async move {
            loop {
                let result = tokio::select! {
                    _ = tx.closed() => break,
                    result = watcher.changed() => result,
                };
                // Decode outside the UI thread. Even unsupported text has exact bytes to verify.
                let update = match result {
                    Ok(bytes) => {
                        let decoded = Format::decode(&bytes);
                        (Some(Arc::new(bytes)), decoded)
                    }
                    Err(error) => (None, Err(error)),
                };
                if tx.send(update).await.is_err() {
                    break;
                }
            }
        });
        let watch = cx.spawn_in(window, async move |view, cx| {
            while let Some((bytes, decoded)) = rx.recv().await {
                if view
                    .update_in(cx, |editor, window, cx| {
                        editor.preview(bytes, decoded, window, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        self.local = Some(Local {
            directory,
            copy: Arc::new(copy),
            revision: 0,
            pending: None,
            issue: None,
            _watch: watch,
        });
    }

    fn preview(
        &mut self,
        bytes: Option<Arc<Vec<u8>>>,
        decoded: Result<(Format, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let local = self.local.as_mut().unwrap();
        let draft = self.draft.as_mut().unwrap();
        local.revision += 1;
        draft.dirty = decoded.is_err() || bytes.as_deref() != Some(&draft.base.bytes);
        local.pending = bytes;
        match decoded {
            Ok((format, text)) => {
                if local.issue.is_some() {
                    if self.staging.is_none() {
                        self.error = None;
                    }
                    if self.focus.is_focused(window) {
                        draft.input.focus_handle(cx).focus(window, cx);
                    }
                }
                local.issue = None;
                draft
                    .input
                    .update(cx, |input, cx| input.set_value(text, window, cx));
                draft.format = format;
            }
            Err(error) => {
                if draft.input.focus_handle(cx).contains_focused(window, cx) {
                    self.focus.focus(window, cx);
                }
                local.issue = Some(error.to_string().into());
            }
        }
        self.title(window);
        cx.notify();
    }

    pub(super) fn reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let copy = self.local.as_ref().unwrap().copy.clone();
        let open = cx.background_spawn(async move { copy.reopen() });
        cx.spawn_in(window, async move |view, cx| {
            if let Err(error) = open.await {
                let _ = view.update(cx, |editor, cx| {
                    editor.failure(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn keep_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let local = self.local.take().unwrap();
        let directory = local.directory.keep();
        window.remove_window();
        cx.spawn(async move |_, cx| {
            // A file removed in the external editor leaves only an empty directory.
            if cx
                .background_spawn(async move { std::fs::remove_dir(&directory) })
                .await
                .is_err()
            {
                cx.update(|cx| cx.reveal_path(local.copy.path()));
            }
        })
        .detach();
    }

    pub(super) fn delete_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let local = self.local.as_ref().unwrap();
        let copy = local.copy.clone();
        let draft = self.draft.as_ref().unwrap();
        let base = draft.base.clone();
        let observed = local.pending.clone();
        self.busy = Some(Operation::Cleanup);
        cx.notify();
        let delete = cx.background_spawn(async move {
            // A save in the other program can precede the watcher notification.
            copy.cleanup(observed.as_deref().unwrap_or(&base.bytes))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = delete.await;
            let _ = view.update_in(cx, |editor, window, cx| match result {
                Ok(()) => window.remove_window(),
                Err(error) => {
                    editor.busy = None;
                    editor.failure(error);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
