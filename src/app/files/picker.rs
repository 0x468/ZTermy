use std::path::Path;

use gpui_kit::*;
use russh_sftp::protocol::SftpString;

use super::{
    Files,
    directory::RemoteItem,
    job::{Job, windows_file_name},
};

impl Files {
    pub(super) fn upload(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_upload(false, window, cx);
    }

    pub(super) fn upload_folder(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_upload(true, window, cx);
    }

    fn choose_upload(&self, folders: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: true,
            prompt: Some(
                if folders {
                    "上传文件夹"
                } else {
                    "上传文件"
                }
                .into(),
            ),
        });
        let parent = self.path.clone();
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = picker.await {
                owner.update(view, cx, |files, window, cx| {
                    files.upload_files(parent, paths, window, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn download_folder(
        &mut self,
        name: SftpString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("下载到".into()),
        });
        let parent = self.path.clone();
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(directory) = paths.into_iter().next()
            {
                let folder = RemoteItem {
                    name,
                    size: None,
                    is_dir: true,
                };
                owner.update(view, cx, |files, window, cx| {
                    files.download_into(parent, directory, vec![folder], window, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn choose_download(
        &self,
        remote: SftpString,
        name: &SftpString,
        size: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let directory = self
            .local_directory(cx)
            .map(Path::to_owned)
            .or_else(std::env::home_dir)
            .unwrap_or_default();
        self.save_as(
            remote,
            windows_file_name(name),
            size,
            &directory,
            window,
            cx,
        );
    }

    pub(super) fn save_as(
        &self,
        remote: SftpString,
        name: Option<&str>,
        size: Option<u64>,
        directory: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picker = cx.prompt_for_new_path(directory, name);
        let owner = self.owner.clone();
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(local))) = picker.await {
                owner.update(view, cx, |files, window, cx| {
                    files.start_transfer(Job::download(remote, local, size), window, cx)
                });
            }
        })
        .detach();
    }
}
