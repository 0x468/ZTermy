use gpui_kit::*;

use super::{Pane, Tool, Workspace};
use crate::app::TaskTab;

impl TaskTab {
    pub(in crate::app) fn sync_panel(&self, window: &mut Window, cx: &mut App) {
        let Some(pane) = self.current().ssh() else {
            return;
        };
        let visible = if Pane::narrow(window) {
            self.compact_tool == Some(Tool::Files) && self.panels.visible(Tool::Files)
        } else {
            self.panels.files_selected()
        };
        if pane.read(cx).files_open != visible {
            pane.update(cx, |pane, cx| {
                pane.apply_layout(visible, self.panels.visible(Tool::Files), window, cx)
            });
        }
    }

    // Explicit file actions can originate inside the SSH view (status bar,
    // Escape or a path in the terminal), independently of the layout menu.
    pub(in crate::app) fn sync_files(&mut self, open: bool, window: &Window) {
        if !Pane::narrow(window) {
            self.panels.sync_files(open);
        } else if open != (self.compact_tool == Some(Tool::Files)) {
            self.compact_tool = open.then_some(Tool::Files);
            if open != self.panels.visible(Tool::Files) {
                self.panels = self.panels.toggle(Tool::Files);
            }
        }
    }
}

impl Workspace {
    pub(in crate::app) fn shown_tool(&self) -> Option<Tool> {
        self.displayed_task()
            .compact_tool
            .filter(|&tool| self.dock.narrow && self.tools().visible(tool))
    }

    pub(in crate::app) fn sync_compact(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let narrow = Pane::narrow(window);
        if self.dock.narrow == narrow {
            return;
        }
        self.dock.narrow = narrow;
        let layout = self.tools();
        let focused = Tool::all().into_iter().find(|&tool| {
            layout.visible(tool) && self.dock.content[tool as usize].contains_focused(window, cx)
        });
        let task = &mut self.tabs[self.active];
        task.compact_tool = if narrow { focused } else { None };
        task.sync_panel(window, cx);
        if self.dock.grips.iter().any(|grip| grip.is_focused(window))
            || (!narrow && focused.is_some_and(|tool| !layout.selected_in_dock(tool)))
        {
            task.current().activate(window, cx);
        }
    }

    pub(super) fn show_compact(
        &mut self,
        tool: Option<Tool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = &mut self.tabs[self.active];
        task.compact_tool = tool;
        task.sync_panel(window, cx);
        match tool {
            Some(tool) => self.focus_tool(tool, window, cx),
            None => task.current().activate(window, cx),
        }
        self.read_current(window, cx);
        cx.notify();
    }
}
