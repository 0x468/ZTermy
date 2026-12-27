mod breadcrumbs;
mod center;
mod columns;
mod conflict;
mod directory;
mod drag;
mod editor;
mod entry;
mod export;
mod filter;
mod follow;
mod header;
mod history;
mod icon;
mod insert;
mod job;
mod local;
mod menu;
mod name;
mod navigation;
mod picker;
mod progress;
mod remote_selection;
mod selection;
mod sort;
mod transfers;
mod view;
mod workspace;

use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui_kit::*;
use russh_sftp::{client::SftpSession, protocol::SftpString};
use tokio::runtime::Handle;
use ztermy::ssh::{Connection, transfer};

pub(super) use center::TransferCenter;
use directory::{Entry, Resolved, Target, split_parent};
pub(super) use editor::{Program, available_editors};
use follow::Follow;
pub(super) use insert::{DraggedPath, GoToTerminal};
use name::NameEdit;
use navigation::Navigation;
use progress::ActiveTransfer;
use workspace::FileWorkspace;

pub(super) struct DismissFiles;
impl EventEmitter<DismissFiles> for Files {}

pub(super) struct OpenSftp(pub SftpString);
impl EventEmitter<OpenSftp> for Files {}

// A hidden side panel can move and lose its old window before GPUI paints
// it again. Route pending work to the owner, independent of the last paint.
#[derive(Clone)]
struct FileWindow(Rc<Cell<AnyWindowHandle>>);

impl FileWindow {
    fn new(window: &Window) -> Self {
        Self(Rc::new(Cell::new(window.window_handle())))
    }

    fn update<T: 'static>(
        &self,
        view: WeakEntity<T>,
        cx: &mut AsyncWindowContext,
        apply: impl FnOnce(&mut T, &mut Window, &mut Context<T>),
    ) {
        let _ = cx.update_window(self.0.get(), |_, window, cx| {
            let _ = view.update(cx, |files, cx| apply(files, window, cx));
        });
    }
}

struct Listing {
    worker: tokio::task::AbortHandle,
    _wait: Task<()>,
}

enum Read {
    Navigate(Option<NavigationDirection>),
    Follow,
}
impl Drop for Listing {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

enum TransferNotice {
    Completed(String, Option<center::DownloadLocation>),
    Error(String),
    CheckStaging(transfer::UnconfirmedUpload),
}

struct AttachedTerminal {
    target: WeakEntity<super::terminal::Terminal>,
    directory: Entity<super::terminal::ShellDirectory>,
}

pub(super) struct Files {
    owner: FileWindow,
    host: SharedString,
    terminal: Option<AttachedTerminal>,
    follow: Option<Follow>,
    connection: Arc<Connection>,
    workspace: Option<FileWorkspace>,
    sftp: Option<Arc<SftpSession>>,
    runtime: Handle,
    path: SftpString,
    entries: Vec<Entry>,
    columns: columns::Columns,
    navigation: Navigation,
    incoming: Option<super::edge_scroll::EdgeScroll>,
    listing: Option<Listing>,
    name_edit: Option<NameEdit>,
    transfer: Option<Entity<ActiveTransfer>>,
    prompt: Option<conflict::Prompt>,
    listing_error: Option<String>,
    transfer_message: Option<TransferNotice>,
    edits: editor::ExternalEdits,
}

impl Files {
    pub fn new(
        connection: Arc<Connection>,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            owner: FileWindow::new(window),
            host: SharedString::default(),
            terminal: None,
            follow: None,
            connection,
            workspace: None,
            sftp: None,
            runtime,
            path: ".".into(),
            entries: Vec::new(),
            columns: columns::Columns::default(),
            navigation: Navigation::new(window, cx),
            incoming: None,
            listing: None,
            name_edit: None,
            transfer: None,
            prompt: None,
            listing_error: None,
            transfer_message: None,
            edits: editor::ExternalEdits::default(),
        }
    }

    pub(super) fn attach(
        &mut self,
        terminal: &Entity<super::terminal::Terminal>,
        cx: &mut Context<Self>,
    ) {
        if self.terminal.is_some() {
            return;
        }
        self.terminal = Some(AttachedTerminal {
            target: terminal.downgrade(),
            directory: terminal.read(cx).shell_directory().clone(),
        });
        if super::settings::preferences(cx).follow_directory {
            self.enable_follow(cx);
        }
    }

    pub fn reconnect(&mut self, connection: Arc<Connection>) {
        self.follow = None;
        self.terminal = None;
        self.listing = None;
        self.name_edit = None;
        self.navigation.address = None;
        self.navigation.filter = None;
        self.navigation.marks.clear();
        self.sftp = None;
        self.connection = connection;
    }

    pub fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sftp.is_none() && self.navigation.address.is_none() && !self.busy() {
            self.open_target(Target::Directory(self.path.clone()), window, cx);
        }
    }

    pub(super) fn cancel_read(&mut self) {
        self.pause_follow();
        self.listing = None;
    }

    pub(super) fn transferring(&self) -> bool {
        self.transfer.is_some()
    }

    fn busy(&self) -> bool {
        self.listing.is_some() || !self.can_edit_address()
    }

    fn can_edit_address(&self) -> bool {
        self.name_edit.is_none() && !self.transferring() && !self.connection.is_closed()
    }

    fn can_write(&self) -> bool {
        self.sftp.is_some() && !self.busy() && self.navigation.address.is_none()
    }

    fn parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The last directory may have been removed while disconnected. Resolve
        // its parent from the canonical name without traversing the missing child.
        let (parent, _) = split_parent(&self.path);
        if self.sftp.is_none() {
            self.path = parent.clone();
            self.entries.clear();
            self.navigation.selected = None;
            self.navigation.marks.clear();
        }
        self.navigation.address = None;
        self.open_target(Target::Directory(parent), window, cx);
    }

    fn open_target(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        self.request(target, None, window, cx);
    }

    fn request(
        &mut self,
        target: Target,
        step: Option<NavigationDirection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Reloading after an upload must not consume the latest Shell change.
        if matches!(&target, Target::Directory(path) if path == &self.path) {
            self.pause_follow();
        } else {
            self.keep_location();
        }
        self.listing_error = None;
        self.listing = Some(self.read_target(target, Read::Navigate(step), window, cx));
        cx.notify();
    }

    fn read_target(
        &self,
        target: Target,
        source: Read,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Listing {
        let session = self.sftp.clone();
        let connection = self.connection.clone();
        let (opening_link, location) = match &target {
            Target::OpenLink(_) => (true, None),
            Target::Address(_, location) => (false, *location),
            Target::Directory(_) => (false, None),
        };
        let order = self.columns.order;
        let job = self.runtime.spawn(async move {
            let sftp = match session {
                Some(sftp) => sftp,
                None => Arc::new(connection.files().await?),
            };
            let resolved = target.resolve(&sftp, order).await?;
            Ok::<_, anyhow::Error>((sftp, resolved))
        });
        let worker = job.abort_handle();
        let owner = self.owner.clone();
        let wait = cx.spawn_in(window, async move |view, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            owner.update(view, cx, |files, window, cx| {
                let step = match source {
                    Read::Navigate(step) => {
                        files.listing = None;
                        step
                    }
                    Read::Follow => {
                        if !files.finish_follow(window, cx) {
                            cx.notify();
                            return;
                        }
                        files.listing_error = None;
                        None
                    }
                };
                match result {
                    Ok((sftp, Resolved::Directory(directory))) => {
                        let selection = files.leave_directory(&directory.path, step);
                        let edit = directory.file.zip(location);
                        files.sftp = Some(sftp);
                        files.show_directory(directory, selection, window, cx);
                        // A delayed lookup must not open a window over a different task.
                        if let Some((index, location)) = edit
                            && files.navigation.row.is_focused(window)
                            && window.is_window_active()
                        {
                            files.edit_entry(index, Some(location), window, cx);
                        }
                    }
                    Ok((_, Resolved::Download { path, name, size })) => {
                        if files.navigation.panel.contains_focused(window, cx) {
                            files.choose_download(path, &name, size, window, cx);
                        }
                    }
                    Err(error) => {
                        files.listing_error = Some(directory::read_error(&error, opening_link));
                        let panel = &files.navigation.panel;
                        if panel.is_focused(window)
                            || (step.is_some() && panel.contains_focused(window, cx))
                        {
                            files.focus_content(window, cx);
                        }
                    }
                }
                cx.notify();
            });
        });
        Listing {
            worker,
            _wait: wait,
        }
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
