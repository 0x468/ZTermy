use super::*;
use anyhow::ensure;

pub(super) struct Local {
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
                    Ok(copy) => editor.watch(copy, window, cx),
                    Err(error) => editor.failure(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn watch(&mut self, copy: CopyFile, window: &mut Window, cx: &mut Context<Self>) {
        let mut watcher = copy.watcher();
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        self.source.runtime.spawn(async move {
            loop {
                let result = tokio::select! {
                    _ = tx.closed() => break,
                    result = watcher.changed() => result,
                };
                if tx.send(result).await.is_err() {
                    break;
                }
            }
        });
        let watch = cx.spawn_in(window, async move |view, cx| {
            while let Some(result) = rx.recv().await {
                if view
                    .update_in(cx, |editor, window, cx| editor.preview(result, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        self.local = Some(Local {
            copy: Arc::new(copy),
            revision: 0,
            pending: None,
            issue: None,
            _watch: watch,
        });
    }

    fn preview(&mut self, result: Result<Vec<u8>>, window: &mut Window, cx: &mut Context<Self>) {
        let local = self.local.as_mut().unwrap();
        let draft = self.draft.as_mut().unwrap();
        local.revision += 1;
        match result.and_then(|bytes| Ok((Format::decode(&bytes)?, bytes))) {
            Ok(((format, text), bytes)) => {
                local.issue = None;
                draft
                    .input
                    .update(cx, |input, cx| input.set_value(text, window, cx));
                draft.format = format;
                draft.dirty = draft.base.bytes != bytes;
                local.pending = Some(Arc::new(bytes));
            }
            Err(error) => {
                local.issue = Some(error.to_string().into());
                draft.dirty = true;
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

    pub(super) fn delete_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let local = self.local.as_ref().unwrap();
        let copy = local.copy.clone();
        let draft = self.draft.as_ref().unwrap();
        let base = draft.base.clone();
        let observed = local.pending.clone();
        let invalid = local.issue.is_some();
        self.busy = Some(Operation::Cleanup);
        cx.notify();
        let delete = cx.background_spawn(async move {
            // A save in the other program can precede the watcher notification.
            let current = copy.read();
            let unchanged = if invalid {
                current.and_then(|bytes| Format::decode(&bytes)).is_err()
            } else {
                &current? == observed.as_deref().unwrap_or(&base.bytes)
            };
            ensure!(unchanged, "本机副本已变化，请核对后再关闭");
            copy.cleanup()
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
