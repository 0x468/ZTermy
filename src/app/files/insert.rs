use std::cell::OnceCell;

use gpui_kit::{prelude::FluentBuilder, *};
use russh_sftp::protocol::SftpString;

use super::{
    Files,
    directory::{RemoteItem, display_path},
    export,
    menu::CopyFileText,
};
use crate::app::{
    tab_order::{Marker, cancel_drag_on_escape, drag_label},
    terminal::Terminal,
    theme,
};

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
pub(in crate::app) struct GoToTerminal(pub Option<String>);

pub(in crate::app) struct DraggedPath {
    pub target: WeakEntity<Terminal>,
    argument: OnceCell<Result<String, &'static str>>,
    file: OnceCell<(SftpString, RemoteItem)>,
}

struct Preview {
    target: Option<WeakEntity<Terminal>>,
    source: AnyWindowHandle,
    name: SharedString,
    offset: Point<Pixels>,
    _cancel: Subscription,
}

impl Files {
    pub(super) fn argument(&self, index: usize) -> Result<String, &'static str> {
        CopyFileText::ShellArgument.text(&self.path, &self.entries[index].name)
    }

    pub(super) fn enter_directory(&self, window: &mut Window, cx: &mut App) {
        let argument = match CopyFileText::ShellArgument.format(self.path.clone()) {
            Ok(path) => path,
            Err(reason) => return theme::warn::<CopyFileText>(reason, window, cx),
        };
        let Some(terminal) = &self.terminal else {
            return;
        };
        if let Ok(true) = terminal
            .target
            .update(cx, |term, cx| term.enter_directory(&argument, window, cx))
        {
            self.return_to_terminal(None, window, cx);
        }
    }

    pub(super) fn return_to_terminal(
        &self,
        text: Option<Result<String, &'static str>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let argument = match text.transpose() {
            Ok(argument) => argument,
            Err(reason) => return theme::warn::<CopyFileText>(reason, window, cx),
        };
        self.navigation
            .panel
            .dispatch_action(&GoToTerminal(argument), window, cx);
    }

    pub(super) fn drag_row(
        &self,
        row: Stateful<Div>,
        index: usize,
        target: WeakEntity<Terminal>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let files = cx.entity();
        let drag = DraggedPath {
            target,
            argument: OnceCell::new(),
            file: OnceCell::new(),
        };
        row.on_drag(drag, move |drag, offset, window, cx| {
            // Freeze the argument at drag start. A refresh may reorder the rows before drop.
            let files = files.read(cx);
            let argument = drag.argument.get_or_init(|| files.argument(index));
            let entry = &files.entries[index];
            if entry.can_transfer() {
                drag.file
                    .get_or_init(|| (files.path.clone(), files.file_info(index)));
            }
            let name = display_path(&entry.name).into_owned().into();
            cx.new(|cx| Preview {
                target: argument.is_ok().then(|| drag.target.clone()),
                source: window.window_handle(),
                offset,
                name,
                _cancel: cancel_drag_on_escape(cx),
            })
        })
    }

    pub(super) fn export_attached(
        &mut self,
        event: &DragMoveEvent<DraggedPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let drag = event.drag(cx);
        if self
            .terminal
            .as_ref()
            .is_some_and(|term| term.target == drag.target)
            && let Some((path, file)) = drag.file.get()
            && *path == self.path
            && export::outside(&event.event, window)
        {
            self.export(vec![file.clone()], window, cx);
        }
    }
}

impl DraggedPath {
    pub fn argument(&self, window: &mut Window, cx: &mut App) -> Option<&str> {
        match self.argument.get().unwrap() {
            Ok(argument) => Some(argument),
            Err(reason) => {
                theme::warn::<CopyFileText>(reason, window, cx);
                None
            }
        }
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mouse = window.mouse_position();
        if window.window_handle() != self.source
            || !Bounds::new(Point::default(), window.viewport_size()).contains(&mouse)
        {
            return div();
        }
        let origin = mouse - self.offset;
        let target = self
            .target
            .as_ref()
            .and_then(WeakEntity::upgrade)
            .and_then(|terminal| terminal.read(cx).path_drop_area())
            .filter(|rect| rect.contains(&mouse));
        div()
            .relative()
            .when_some(target, |layer, rect| {
                layer.child(Marker::Merge(rect).view(origin, cx))
            })
            .child(
                drag_label(origin, mouse, px(220.), window, cx)
                    .text_xs()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(self.name.clone()),
            )
    }
}
