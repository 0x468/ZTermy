use gpui_kit::{
    component::{
        Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::profiles::Login;

use super::{
    SavedConnections, SavedList,
    sidebar::{HostSidebar, Placement},
};
use crate::app::{NewTab, pane::Purpose};

pub(in crate::app) struct OpenHost(pub Login, pub Purpose);

pub(in crate::app) struct Hosts {
    saved: Entity<SavedConnections>,
    list: SavedList,
    create: FocusHandle,
}

impl EventEmitter<OpenHost> for Hosts {}

impl Focusable for Hosts {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.list.has_entries() {
            self.list.field.focus_handle(cx)
        } else {
            self.create.clone()
        }
    }
}

impl Hosts {
    pub fn new(
        saved: Entity<SavedConnections>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            list: SavedList::new(&saved, window, cx),
            saved,
            create: cx.focus_handle(),
        }
    }
}

impl HostSidebar for Hosts {
    const DOCK: bool = true;

    fn saved(&self) -> &Entity<SavedConnections> {
        &self.saved
    }

    fn list(&self) -> &SavedList {
        &self.list
    }
    fn list_mut(&mut self) -> &mut SavedList {
        &mut self.list
    }

    fn disabled(&self, cx: &App) -> bool {
        self.saved.read(cx).busy
    }

    fn activate_host(
        &mut self,
        login: &Login,
        files: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let purpose = if files {
            Purpose::Sftp
        } else {
            Purpose::Terminal
        };
        cx.emit(OpenHost(login.clone(), purpose));
    }
}

impl Render for Hosts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div().size_full().flex().flex_col().overflow_hidden();
        if !self.list.has_entries() {
            return body
                .items_center()
                .justify_center()
                .gap_1()
                .when_some(self.saved.read(cx).error.clone(), |body, error| {
                    body.child(
                        Button::new("reload-hosts")
                            .ghost()
                            .small()
                            .label("重新读取")
                            .tooltip(error)
                            .on_click(cx.listener(|hosts, _, _, cx| {
                                hosts.saved.update(cx, |saved, cx| saved.refresh(cx))
                            })),
                    )
                })
                .child(
                    Button::new("create-host")
                        .small()
                        .track_focus(&self.create)
                        .label("新建连接")
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(NewTab), cx)),
                );
        }
        body.child(self.sidebar(Placement::Dock, window, cx))
    }
}
