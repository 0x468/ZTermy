use std::{
    cell::OnceCell,
    ffi::{OsStr, OsString},
    path::PathBuf,
};

use gpui_kit::{prelude::FluentBuilder, *};
use russh_sftp::protocol::SftpString;

use super::{
    Files,
    directory::{RemoteItem, display_path},
    export,
};
use crate::app::{
    edge_scroll::EdgeScroll,
    row_list::RowList,
    tab_order::{Marker, cancel_drag_on_escape, drag_label},
};

enum Sources {
    Local(Vec<OsString>),
    Remote(Vec<RemoteItem>),
}

struct Drag {
    owner: WeakEntity<Files>,
    window: AnyWindowHandle,
    local: PathBuf,
    remote: SftpString,
    sources: Sources,
}

#[derive(Default)]
pub(super) struct FileDrag(OnceCell<Entity<Preview>>);

struct Preview {
    drag: Drag,
    scroll: ScrollHandle,
    edge: EdgeScroll,
    name: SharedString,
    offset: Point<Pixels>,
    _cancel: Subscription,
}

pub(super) fn upload(
    row: Stateful<Div>,
    owner: WeakEntity<Files>,
    names: impl Fn(&App) -> Vec<OsString> + 'static,
) -> Stateful<Div> {
    attach(row, owner, move |_, cx| Sources::Local(names(cx)))
}

pub(super) fn download(row: Stateful<Div>, index: usize, cx: &Context<Files>) -> Stateful<Div> {
    attach(row, cx.weak_entity(), move |files, _| {
        Sources::Remote(files.dragged_files(index))
    })
}

fn attach(
    row: Stateful<Div>,
    owner: WeakEntity<Files>,
    source: impl Fn(&Files, &App) -> Sources + 'static,
) -> Stateful<Div> {
    row.on_drag(FileDrag::default(), move |payload, offset, window, cx| {
        // Capture names and both directories once, when the pointer starts a drag.
        payload
            .0
            .get_or_init(|| {
                let entity = owner.upgrade().unwrap();
                let files = entity.read(cx);
                let local = files.workspace.as_ref().unwrap().local.read(cx);
                let drag = Drag {
                    owner: owner.clone(),
                    window: window.window_handle(),
                    local: local.directory().unwrap().to_owned(),
                    remote: files.path.clone(),
                    sources: source(files, cx),
                };
                let (name, list) = match &drag.sources {
                    Sources::Local(names) => (
                        match names.as_slice() {
                            [name] => name.to_string_lossy().into_owned(),
                            _ => format!("{} 个项目", names.len()),
                        },
                        &files.navigation.list,
                    ),
                    Sources::Remote(items) => (
                        match items.as_slice() {
                            [item] => display_path(&item.name).into_owned(),
                            _ => format!("{} 个项目", items.len()),
                        },
                        &local.list,
                    ),
                };
                let scroll = list.scroll_handle();
                cx.new(|cx| {
                    cx.on_release(|view: &mut Preview, _| view.edge.restore())
                        .detach();
                    Preview {
                        drag,
                        name: name.into(),
                        scroll,
                        offset,
                        edge: EdgeScroll::default(),
                        _cancel: cancel_drag_on_escape(cx),
                    }
                })
            })
            .clone()
    })
}

pub(super) type Destination<T> = (Marker, Option<T>);

pub(super) fn destination<T>(
    list: &RowList,
    mouse: Point<Pixels>,
    folder: impl FnOnce(usize) -> Option<T>,
) -> Option<Destination<T>> {
    let (area, child) = list.drop_area(mouse, folder)?;
    Some((Marker::Merge(area), child))
}

enum CopyTo<'a> {
    Remote(&'a [OsString], Option<&'a SftpString>),
    Local(&'a [RemoteItem], Option<&'a OsStr>),
}

impl Drag {
    fn target<'a>(
        &'a self,
        files: &'a Files,
        window: &Window,
        cx: &'a App,
    ) -> Option<(Marker, CopyTo<'a>)> {
        if self.window != window.window_handle()
            || !files.navigation.panel.is_rendered(window)
            || !files.can_write()
            || files.path != self.remote
        {
            return None;
        }
        let local = files.workspace.as_ref()?.local.read(cx);
        if local.directory()? != self.local {
            return None;
        }
        let mouse = window.mouse_position();
        match &self.sources {
            Sources::Local(names) => {
                let (marker, folder) = files.upload_target(mouse)?;
                Some((marker, CopyTo::Remote(names, folder)))
            }
            Sources::Remote(items) => {
                let (marker, folder) = local.drop_directory(mouse)?;
                Some((marker, CopyTo::Local(items, folder)))
            }
        }
    }
}

impl Files {
    fn export_selection(
        &mut self,
        event: &DragMoveEvent<FileDrag>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !export::outside(&event.event, window) {
            return;
        }
        let preview = event.drag(cx).0.get().unwrap().clone();
        let drag = &preview.read(cx).drag;
        if drag.owner == cx.weak_entity()
            && drag.remote == self.path
            && let Sources::Remote(items) = &drag.sources
            && !items.iter().any(|item| item.is_dir)
        {
            let offered = items
                .iter()
                .map(|item| (item.name.clone(), item.size))
                .collect();
            self.export(offered, window, cx);
        }
    }

    fn upload_target(&self, mouse: Point<Pixels>) -> Option<Destination<&SftpString>> {
        destination(&self.navigation.list, mouse, |row| {
            if row >= self.row_count() {
                return None;
            }
            let entry = &self.entries[self.entry_index(row)];
            entry.kind.is_dir().then_some(&entry.name)
        })
    }

    fn upload_parent(&self, folder: Option<&SftpString>) -> SftpString {
        folder.map_or_else(|| self.path.clone(), |child| self.path.join(child))
    }

    // Windows paints the dragged file. Only the destination is drawn in the list.
    pub(super) fn accept_upload(
        &mut self,
        list: Div,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut list = list
            .on_drag_move(cx.listener(Self::export_selection))
            .on_drag_move(cx.listener(Self::export_attached))
            .on_drag_move(
                cx.listener(|files, event: &DragMoveEvent<ExternalPaths>, _, _| {
                    if event.bounds.contains(&event.event.position) {
                        files.incoming.get_or_insert_default();
                    }
                }),
            )
            .on_file_drop_exit(cx.listener(|files, _, _, _| {
                // The next window can receive the same drag before this one repaints.
                if let Some(mut edge) = files.incoming.take() {
                    edge.restore();
                }
            }))
            .on_drop(cx.listener(Self::drop_external));
        if let Some(mut edge) = self.incoming.take() {
            let mouse = window.mouse_position();
            if cx.has_active_drag()
                && self.can_write()
                && let Some((marker, _)) = self.upload_target(mouse)
            {
                let scroll = self.navigation.list.scroll_handle();
                edge.track(mouse, &scroll, Axis::Vertical, window);
                list = list.child(marker.view(scroll.bounds().origin, cx));
                self.incoming = Some(edge);
            } else {
                edge.restore();
            }
        }
        list
    }

    fn drop_external(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, folder)) = self.upload_target(window.mouse_position()) else {
            return;
        };
        if !self.can_write() {
            return self.transfer_error("当前目录暂时无法上传", cx);
        }
        let parent = self.upload_parent(folder);
        self.incoming = None;
        self.upload_files(parent, paths.paths().to_vec(), window, cx);
    }

    pub(super) fn drop_file(
        &mut self,
        payload: &FileDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preview = payload.0.get().unwrap();
        let drag = &preview.read(cx).drag;
        if drag.owner != cx.weak_entity() {
            return;
        }
        match drag.target(self, window, cx) {
            Some((_, CopyTo::Remote(names, folder))) => {
                let parent = self.upload_parent(folder);
                let paths = names.iter().map(|name| drag.local.join(name)).collect();
                self.upload_files(parent, paths, window, cx);
            }
            Some((_, CopyTo::Local(items, folder))) => {
                self.download_files(items.to_vec(), folder.map(OsStr::to_owned), window, cx);
            }
            None => return,
        }
        preview.update(cx, |preview, _| preview.edge.keep());
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mouse = window.mouse_position();
        let origin = mouse - self.offset;
        let Some(owner) = self.drag.owner.upgrade() else {
            return div();
        };
        if self.drag.window != window.window_handle()
            || !Bounds::new(Point::default(), window.viewport_size()).contains(&mouse)
        {
            self.edge.restore();
            return div();
        }
        let target = self.drag.target(owner.read(cx), window, cx);
        if target.is_some() {
            self.edge.track(mouse, &self.scroll, Axis::Vertical, window);
        } else {
            self.edge.restore();
        }
        div()
            .relative()
            .when_some(target.as_ref(), |layer, (marker, _)| {
                layer.child(marker.view(origin, cx))
            })
            .child(
                drag_label(origin, mouse, px(240.), window, cx)
                    .text_xs()
                    .flex()
                    .gap_2()
                    .when_some(target, |label, (_, plan)| {
                        label.child(match plan {
                            CopyTo::Remote(..) => "上传",
                            CopyTo::Local(..) => "下载",
                        })
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .child(self.name.clone()),
                    ),
            )
    }
}
