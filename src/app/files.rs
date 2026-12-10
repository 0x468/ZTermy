use gpui_kit::prelude::FluentBuilder;
use std::{path::PathBuf, sync::Arc};

use gpui_kit::{
    component::{
        ActiveTheme, Disableable, IconName, Sizable,
        button::{Button, ButtonVariants},
        label::Label,
    },
    *,
};
use russh_sftp::{
    client::SftpSession,
    protocol::{FileType, SftpString},
};
use tokio::{
    runtime::Handle,
    sync::{oneshot, watch},
};
use ztermy::ssh::{Connection, transfer};

struct Entry {
    name: SftpString,
    kind: FileType,
    size: Option<u64>,
}
struct ActiveTransfer {
    stop: Option<oneshot::Sender<()>>,
}

pub(super) struct Files {
    connection: Arc<Connection>,
    sftp: Option<Arc<SftpSession>>,
    runtime: Handle,
    path: SftpString,
    entries: Vec<Entry>,
    loading: bool,
    transfer: Option<ActiveTransfer>,
    message: Option<String>,
}

impl Files {
    pub fn new(
        connection: Arc<Connection>,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            connection,
            sftp: None,
            runtime,
            path: ".".into(),
            entries: Vec::new(),
            loading: false,
            transfer: None,
            message: None,
        };
        view.list(".".into(), window, cx);
        view
    }

    fn busy(&self) -> bool {
        self.loading || self.transfer.is_some()
    }

    fn list(&mut self, path: SftpString, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.sftp.clone();
        let connection = self.connection.clone();
        self.loading = true;
        self.message = None;
        let job = self.runtime.spawn(async move {
            let sftp = match session {
                Some(sftp) => sftp,
                None => Arc::new(connection.files().await?),
            };
            let path = sftp.canonicalize(path).await?;
            let mut entries = sftp
                .read_dir(&path)
                .await?
                .map(|e| Entry {
                    name: e.file_name(),
                    kind: e.file_type(),
                    size: e.metadata().size,
                })
                .collect::<Vec<_>>();
            entries.sort_by(|a, b| {
                b.kind
                    .is_dir()
                    .cmp(&a.kind.is_dir())
                    .then_with(|| a.name.cmp(&b.name))
            });
            Ok::<_, anyhow::Error>((sftp, path, entries))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update_in(cx, |files, _, cx| {
                files.loading = false;
                match result {
                    Ok((sftp, path, entries)) => {
                        files.sftp = Some(sftp);
                        files.path = path;
                        files.entries = entries;
                    }
                    Err(error) => files.message = Some(format!("读取目录失败 · {error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn upload(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("上传文件".into()),
        });
        let parent = self.path.clone();
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(local) = paths.into_iter().next()
            {
                let _ = view.update_in(cx, |files, window, cx| {
                    if let Some(name) = local.file_name().and_then(|s| s.to_str()) {
                        files.start_transfer(parent.join(name), local, true, window, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn open(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let entry = &self.entries[index];
        let remote = self.path.join(&entry.name);
        if entry.kind.is_dir() {
            self.list(remote, window, cx);
            return;
        }
        let name = entry.name.to_string_lossy();
        let suggested = (!name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*']))
            .then_some(name.as_ref());
        let picker = cx.prompt_for_new_path(&std::env::home_dir().unwrap_or_default(), suggested);
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(local))) = picker.await {
                let _ = view.update_in(cx, |files, window, cx| {
                    files.start_transfer(remote, local, false, window, cx)
                });
            }
        })
        .detach();
    }

    fn start_transfer(
        &mut self,
        remote: SftpString,
        local: PathBuf,
        upload: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sftp) = self.sftp.clone() else {
            return;
        };
        let (stop, cancel) = oneshot::channel();
        let (report, mut progress) = watch::channel(0u64);
        let name = local
            .file_name()
            .unwrap_or(local.as_os_str())
            .to_string_lossy()
            .into_owned();
        self.message = Some(format!("{name} · 0 B"));
        self.transfer = Some(ActiveTransfer { stop: Some(stop) });
        let mut job = self.runtime.spawn(async move {
            let update = |n| {
                report.send_replace(n);
            };
            if upload {
                transfer::upload(&sftp, &local, remote, cancel, update).await
            } else {
                transfer::download(&sftp, remote, &local, cancel, update).await
            }
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = loop {
                tokio::select! {
                    result = &mut job => break result.map_err(anyhow::Error::from).and_then(|r| r),
                    Ok(()) = progress.changed() => {
                        let bytes = *progress.borrow_and_update();
                        if view.update_in(cx, |files, _, cx| {
                            files.message = Some(format!("{name} · {}", byte_size(bytes))); cx.notify();
                        }).is_err() { return; }
                    }
                }
            };
            let _ = view.update_in(cx, |files, window, cx| {
                files.transfer = None;
                if upload && result.is_ok() { files.list(files.path.clone(), window, cx); }
                files.message = Some(match result {
                    Ok(n) => format!("{name} · {} 已完成", byte_size(n)),
                    Err(error) => format!("{error:#}"),
                });
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn rows(&self, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> Vec<Div> {
        range
            .map(|index| {
                let entry = &self.entries[index];
                let folder = entry.kind.is_dir();
                let name = entry.name.to_string_lossy().into_owned();
                let icon = if folder {
                    IconName::Folder
                } else {
                    IconName::File
                };
                div()
                    .h(px(34.))
                    .w_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div().flex_1().min_w_0().overflow_hidden().child(
                            Button::new(("file", index))
                                .ghost()
                                .small()
                                .icon(icon)
                                .label(name)
                                .disabled(self.busy() || !(folder || entry.kind.is_file()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open(index, window, cx)
                                })),
                        ),
                    )
                    .when(!folder, |row| {
                        row.when_some(entry.size, |row, n| {
                            row.child(
                                Label::new(byte_size(n))
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            )
                        })
                    })
            })
            .collect()
    }
}

fn byte_size(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let mut value = n as f64 / 1024.;
    for unit in ["KiB", "MiB", "GiB"] {
        if value < 1024. {
            return format!("{value:.1} {unit}");
        }
        value /= 1024.;
    }
    format!("{value:.1} TiB")
}

impl Render for Files {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .child(
                div()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(Label::new("远端文件").font_weight(FontWeight::SEMIBOLD))
                            .child(
                                Button::new("upload")
                                    .small()
                                    .label("上传")
                                    .disabled(busy || self.sftp.is_none())
                                    .on_click(cx.listener(Self::upload)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("parent")
                                    .small()
                                    .ghost()
                                    .label("上一级")
                                    .disabled(busy || self.path == "/")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.list(this.path.join(".."), window, cx)
                                    })),
                            )
                            .child(
                                Button::new("refresh-files")
                                    .small()
                                    .ghost()
                                    .label("刷新")
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.list(this.path.clone(), window, cx)
                                    })),
                            ),
                    )
                    .child(
                        Label::new(self.path.to_string_lossy().into_owned())
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                uniform_list(
                    "files-list",
                    self.entries.len(),
                    cx.processor(|this, range, _, cx| this.rows(range, cx)),
                )
                .flex_1(),
            )
            .when(self.loading, |panel| {
                panel.child(Label::new("读取中…").m_2())
            })
            .when_some(self.message.clone(), |panel, text| {
                panel.child(div().p_2().child(Label::new(text)))
            })
            .when_some(self.transfer.as_ref(), |panel, active| {
                panel.child(
                    Button::new("cancel-transfer")
                        .label("取消传输")
                        .disabled(active.stop.is_none())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(stop) = this.transfer.as_mut().and_then(|t| t.stop.take()) {
                                let _ = stop.send(());
                            }
                            cx.notify();
                        })),
                )
            })
    }
}
