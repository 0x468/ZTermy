use std::io::Write;

use super::*;
use anyhow::Context as _;

impl RemoteEditor {
    pub(super) fn can_save(&self) -> bool {
        self.dirty() && self.busy.is_none()
    }

    pub(super) fn save(&mut self, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_save() {
            return;
        }
        if self.source.connection.is_closed() {
            self.error = Some("远端连接已断开".into());
            cx.notify();
            return;
        }
        let draft = self.draft.as_ref().unwrap();
        let text = draft.input.read(cx).text().clone();
        let format = draft.format;
        let base = draft.base.clone();
        let connection = self.source.connection.clone();
        let sftp = self.source.sftp.clone();
        let path = self.source.path.clone();
        self.busy = Some(Operation::Save { close });
        self.staging = None;
        self.error = None;
        cx.notify();
        let save = self.source.runtime.spawn(async move {
            let bytes = format.encode(&text)?;
            let saved = edit::save(&connection, &sftp, &path, &base, bytes).await?;
            Ok::<_, anyhow::Error>((saved, text))
        });
        let source = self.source.clone();
        cx.spawn_in(window, async move |view, cx| {
            let result = save
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            if result.is_ok() {
                source.refresh(cx);
            }
            let _ = view.update_in(cx, |editor, window, cx| {
                let close = editor.busy.take() == Some(Operation::Save { close: true });
                match result {
                    Ok((snapshot, clean)) => {
                        let draft = editor.draft.as_mut().unwrap();
                        draft.base = Arc::new(snapshot);
                        draft.clean = clean;
                        // Keep changes made while the save was in flight.
                        draft.dirty = draft.input.read(cx).text() != &draft.clean;
                        editor.title(window);
                        if close && !editor.dirty() {
                            window.remove_window();
                        }
                    }
                    Err(error) => editor.failure(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.draft.as_ref().unwrap();
        let text = draft.input.read(cx).text().clone();
        let format = draft.format;
        let name = SftpString::from(self.source.name.as_ref());
        let home = std::env::home_dir().unwrap_or_default();
        let picker = cx.prompt_for_new_path(&home, windows_file_name(&name));
        self.busy = Some(Operation::Export);
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let save = async {
                if let Some(path) = picker.await?? {
                    cx.background_spawn(async move {
                        let bytes = format.local_bytes(&text);
                        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
                        file.write_all(&bytes)?;
                        file.persist_noclobber(path)
                            .context("无法另存，请选择未占用的文件名")?;
                        Ok::<_, anyhow::Error>(())
                    })
                    .await?;
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            let _ = view.update(cx, |editor, cx| {
                editor.busy = None;
                if let Err(error) = save {
                    editor.failure(error);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
