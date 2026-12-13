use super::{Dock, PanelLayout, Tool, Workspace, drag::DragTool};
use crate::app::{SessionTab, theme};
use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, Sizable,
        tab::{Tab, TabBar},
    },
    prelude::FluentBuilder,
    *,
};

impl Tool {
    fn short_title(self) -> &'static str {
        match self {
            Self::Hosts => "主机",
            Self::Files => "文件",
            Self::Transfers => "传输",
        }
    }

    pub(super) fn icon(self) -> Icon {
        use gpui_kit::assets::IconName;
        Icon::new(match self {
            Self::Hosts => IconName::Server,
            Self::Files => IconName::FolderOpen,
            Self::Transfers => IconName::ArrowUpDown,
        })
    }
}

impl PanelLayout {
    fn pages(self, dock: Option<Dock>) -> impl Iterator<Item = Option<Tool>> + Clone {
        dock.is_none()
            .then_some(None)
            .into_iter()
            .chain(self.tabs(dock).map(Some))
    }
}

impl SessionTab {
    fn file_owner(&self, cx: &App) -> impl IntoElement + use<> {
        let source = self.source_title();
        let label: SharedString = format!("远端文件 · {source}").into();
        div()
            .id(("file-owner", self.id()))
            .role(Role::Label)
            .aria_value(label.clone())
            .tooltip(theme::text_tooltip(label))
            .h_full()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_end()
            .px_2()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(source),
            )
    }
}

impl Workspace {
    fn select_tool(&mut self, page: Option<Tool>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tool) = page
            && !self.dock.narrow
        {
            let current = self.tabs[self.active].panels;
            self.set_layout(current.place(tool, current.position(tool)), window, cx);
            if tool == Tool::Hosts {
                self.focus_tool(tool, window, cx);
            }
        } else {
            self.show_compact(page, window, cx);
        }
    }

    fn adjacent_page(&self, dock: Option<Dock>, previous: bool) -> Option<Option<Tool>> {
        let layout = self.tools();
        let current = match dock {
            Some(_) => layout.selected(dock),
            None => self.shown_tool(),
        };
        let mut pages = layout.pages(dock);
        let index = pages.clone().position(|page| page == current)?;
        let next = Self::wheel_index(index, pages.clone().count(), previous)?;
        pages.nth(next)
    }

    pub(super) fn panel_header(
        &self,
        layout: PanelLayout,
        active: Option<Tool>,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let dock = active.filter(|_| !compact).map(|t| layout.position(t));
        let pages = layout.pages(dock);
        let count = pages.clone().count();
        let selected = pages.clone().position(|page| page == active).unwrap();
        let task = &self.tabs[self.active];
        let split = task.sessions.len() > 1;
        let show_owner = split && active == Some(Tool::Files);
        // Keep the same tab positions when another tool in this group becomes active.
        let grouped = split && count > 1 && pages.clone().any(|p| p == Some(Tool::Files));
        let short = grouped && !compact;
        let icons = if grouped {
            compact && count < 4
        } else {
            compact || count < 3
        };
        let mut tabs = TabBar::new(("panel-tabs", dock.map_or(3, |d| d as usize)))
            .folder()
            .small()
            .when(!show_owner, |tabs| tabs.w_full())
            .when(show_owner, |tabs| tabs.flex_none())
            .selected_index(selected)
            .when_some(dock, |bar, d| bar.track_scroll(&self.dock.tabs[d as usize]));
        for page in pages {
            let title = page.map_or("终端", Tool::title);
            let caption = if short {
                page.map_or(title, Tool::short_title)
            } else {
                title
            };
            let tab = Tab::new()
                .aria_label(format!("{title}面板"))
                .when(icons, |tab| {
                    let icon = page.map_or_else(|| Icon::new(IconName::SquareTerminal), Tool::icon);
                    tab.prefix(icon.small())
                })
                .when(short, |tab| tab.tooltip(theme::text_tooltip(title.into())))
                .child(div().text_xs().child(caption))
                .capture_any_mouse_down(|_, window, _| window.prevent_default())
                .on_click(
                    cx.listener(move |this, _, window, cx| this.select_tool(page, window, cx)),
                );
            tabs = tabs.child(
                if let Some(tool) = page
                    && !compact
                {
                    DragTool::attach(tool, tab.cursor_grab(), cx)
                } else {
                    tab
                },
            );
        }
        div()
            .h(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pr_1()
            .bg(cx.theme().tokens.tab_bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_end()
                    .when(count > 1, |header| {
                        header.child(Self::wheel_switch(
                            move |this, previous| this.adjacent_page(dock, previous),
                            Self::select_tool,
                            cx,
                        ))
                    })
                    .child(tabs)
                    .when(show_owner, |row| row.child(task.current().file_owner(cx))),
            )
    }
}
