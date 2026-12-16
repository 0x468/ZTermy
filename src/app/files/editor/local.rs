use super::*;
use std::{collections::HashSet, path::PathBuf};

#[derive(Default)]
pub(in crate::app::files) struct ExternalEdits {
    opening: HashSet<SftpString>,
    pub(super) copies: Vec<Local>,
}

pub(super) struct Local {
    pub source: Source,
    pub copy: Arc<CopyFile>,
    base: Arc<Snapshot>,
    // Store only changes. Unsupported content still has exact bytes to verify.
    pub pending: Option<Arc<Vec<u8>>>,
    pub issue: Option<SharedString>,
    pub error: Option<SharedString>,
    pub busy: bool,
    _watch: Task<()>,
}

impl Source {
    pub(super) fn external(
        &self,
        program: Program,
        custom: Option<PathBuf>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let source = self.clone();
        // F4 can run during an update of the file list. Launch only if it still exists.
        window.defer(cx, move |window, cx| {
            let _ = source.view.clone().update(cx, |files, cx| {
                let edits = &mut files.edits;
                if let Some(i) = edits
                    .copies
                    .iter()
                    .position(|local| local.source.path == source.path)
                {
                    let local = edits.copies.remove(i);
                    local.reopen(Some((program, custom)), window, cx);
                    edits.copies.push(local);
                    cx.notify();
                    return;
                }
                if !edits.opening.insert(source.path.clone()) {
                    return;
                }
                let sftp = source.sftp.clone();
                let path = source.path.clone();
                let name = source.name.clone();
                let load = source.runtime.spawn(async move {
                    let base = edit::read(&sftp, &path).await?;
                    text::validate(&base.bytes)?;
                    tokio::task::spawn_blocking(move || {
                        let copy = CopyFile::open(program, custom, &name, &base.bytes)?;
                        Ok::<_, anyhow::Error>((base, copy))
                    })
                    .await?
                });
                cx.spawn_in(window, async move |view, cx| {
                    let result = load.await.map_err(anyhow::Error::from).and_then(|r| r);
                    source.owner.clone().update(view, cx, |files, window, cx| {
                        files.edits.opening.remove(&source.path);
                        match result {
                            Ok((base, copy)) => {
                                let local = Local::watch(source, base, copy, window, cx);
                                files.edits.copies.push(local);
                                cx.notify();
                            }
                            Err(error) => window.push_notification(error.to_string(), cx),
                        }
                    });
                })
                .detach();
            });
        });
    }
}

impl Files {
    pub(in crate::app) fn external_count(&self) -> usize {
        self.edits.copies.len() + self.edits.opening.len()
    }

    pub(super) fn local_mut(&mut self, copy: &Arc<CopyFile>) -> Option<&mut Local> {
        self.edits
            .copies
            .iter_mut()
            .find(|item| Arc::ptr_eq(&item.copy, copy))
    }
}

impl Local {
    fn watch(
        source: Source,
        base: Snapshot,
        copy: CopyFile,
        window: &mut Window,
        cx: &mut Context<Files>,
    ) -> Self {
        let mut watcher = copy.watcher();
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        source.runtime.spawn(async move {
            loop {
                let result = tokio::select! {
                    _ = tx.closed() => break,
                    result = watcher.changed() => result,
                };
                let update = match result {
                    Ok(bytes) => {
                        let issue = text::validate(&bytes).err();
                        (Some(Arc::new(bytes)), issue)
                    }
                    Err(error) => (None, Some(error)),
                };
                if tx.send(update).await.is_err() {
                    break;
                }
            }
        });
        let copy = Arc::new(copy);
        let watched = copy.clone();
        let watch = cx.spawn_in(window, async move |view, cx| {
            while let Some((bytes, issue)) = rx.recv().await {
                if view
                    .update(cx, |files, cx| {
                        let Some(local) = files.local_mut(&watched) else {
                            return;
                        };
                        local.pending = bytes.filter(|b| local.busy || **b != local.base.bytes);
                        local.issue = issue.map(|e| e.to_string().into());
                        if local.issue.is_none() {
                            local.error = None;
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            source,
            copy,
            pending: None,
            base: Arc::new(base),
            issue: None,
            error: None,
            busy: false,
            _watch: watch,
        }
    }

    pub(super) fn dirty(&self) -> bool {
        self.pending.is_some() || self.issue.is_some()
    }

    pub(super) fn reopen(
        &self,
        other: Option<(Program, Option<PathBuf>)>,
        window: &mut Window,
        cx: &mut Context<Files>,
    ) {
        let copy = self.copy.clone();
        let open = cx.background_spawn(async move { copy.reopen(other) });
        let owner = self.source.owner.clone();
        cx.spawn_in(window, async move |view, cx| {
            if let Err(error) = open.await {
                owner.update(view, cx, |_, window, cx| {
                    window.push_notification(error.to_string(), cx)
                });
            }
        })
        .detach();
    }

    pub(super) fn upload(&mut self, window: &mut Window, cx: &mut Context<Files>) {
        let source = self.source.clone();
        let copy = self.copy.clone();
        let base = self.base.clone();
        let expected = self.pending.clone().unwrap();
        let verify = copy.clone();
        let path = source.path.clone();
        let connection = source.connection.clone();
        let sftp = source.sftp.clone();
        self.busy = true;
        self.error = None;
        cx.notify();
        let save = source.runtime.spawn(async move {
            let bytes = tokio::task::spawn_blocking(move || verify.verified(&expected)).await??;
            edit::save(&connection, &sftp, &path, &base, bytes).await
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = save.await.map_err(anyhow::Error::from).and_then(|r| r);
            if result.is_ok() {
                source.refresh(cx);
            }
            let _ = view.update(cx, |files, cx| {
                let Some(local) = files.local_mut(&copy) else {
                    return;
                };
                local.busy = false;
                match result {
                    Ok(base) => {
                        local.pending = local.pending.take().filter(|bytes| **bytes != base.bytes);
                        local.base = Arc::new(base);
                    }
                    Err(e) => match e.downcast::<UnconfirmedUpload>() {
                        Ok(staging) => {
                            files.transfer_message =
                                Some(super::super::TransferNotice::CheckStaging(staging))
                        }
                        Err(e) => local.error = Some(e.to_string().into()),
                    },
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn discard(
        &mut self,
        expected: Option<Arc<Vec<u8>>>,
        window: &mut Window,
        cx: &mut Context<Files>,
    ) {
        let copy = self.copy.clone();
        let check = copy.clone();
        self.busy = true;
        cx.notify();
        let base = self.base.clone();
        let delete = cx.background_spawn(async move {
            check.cleanup(expected.as_deref().unwrap_or(&base.bytes))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = delete.await;
            let _ = view.update(cx, |files, cx| {
                match result {
                    Ok(()) => files
                        .edits
                        .copies
                        .retain(|item| !Arc::ptr_eq(&item.copy, &copy)),
                    Err(error) => {
                        if let Some(local) = files.local_mut(&copy) {
                            local.busy = false;
                            local.error = Some(error.to_string().into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
