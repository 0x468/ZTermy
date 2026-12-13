use std::path::Path;

use gpui_kit::*;
use serde::{Deserialize, Serialize};
use ztermy::ssh::{
    Endpoint, TerminalOptions,
    profiles::{Authentication, Login},
};

use super::super::{
    PanelLayout, SessionTab, Shell, Workspace, pane::Purpose, preferences, splits::SavedTree,
    tab::TabContent,
};

pub(super) const FILE: &str = "workspace.json";

// Deliberately narrower than Login. Credentials and key locations belong to
// the directory entry the user chooses to use when connecting.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::app) struct Remote {
    pub purpose: Purpose,
    endpoint: Endpoint,
    name: String,
    terminal: TerminalOptions,
    key: bool,
}

impl Remote {
    fn new(purpose: Purpose, login: &Login) -> Self {
        Self {
            purpose,
            endpoint: login.endpoint.clone(),
            name: login.name.clone(),
            terminal: login.terminal,
            key: login.key_path().is_some(),
        }
    }

    pub fn form(&self) -> Login {
        Login {
            endpoint: self.endpoint.clone(),
            name: self.name.clone(),
            terminal: self.terminal,
            auth: if self.key {
                Authentication::Key {
                    path: Default::default(),
                    ask_passphrase: false,
                }
            } else {
                Authentication::Password
            },
            protected: None,
            group: String::new(),
            tags: vec![],
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::app) enum Target {
    Local(Shell),
    Remote(Remote),
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::app) struct Leaf {
    pub target: Target,
    pub custom_name: Option<String>,
    pub number: u32,
    pub focused: bool,
}

impl Leaf {
    fn capture(session: &SessionTab, focused: bool, cx: &App) -> Option<Self> {
        let target = match &session.content {
            TabContent::Local(tab) => Target::Local(tab.read(cx).shell),
            TabContent::Ssh(pane) => {
                let pane = pane.read(cx);
                Target::Remote(if let Some(login) = pane.session_login() {
                    Remote::new(pane.purpose, login)
                } else {
                    pane.restoring.as_deref()?.clone()
                })
            }
            TabContent::Offline(page) => page.read(cx).target.clone(),
        };
        Some(Self {
            target,
            custom_name: session.custom_name.as_ref().map(ToString::to_string),
            number: session.source_number().unwrap_or(1) as u32,
            focused,
        })
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Group {
    pub tree: SavedTree<Leaf>,
    pub panels: PanelLayout,
    pub restore: Option<PanelLayout>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct Placement {
    pub bounds: Bounds<Pixels>,
    pub maximized: bool,
}

impl Placement {
    pub fn capture(window: &Window) -> Self {
        let bounds = window.window_bounds();
        Self {
            bounds: bounds.get_bounds(),
            maximized: matches!(bounds, WindowBounds::Maximized(_)),
        }
    }

    pub fn on_screen(self, cx: &App) -> WindowBounds {
        let mut bounds = self.bounds;
        let center = bounds.center();
        let Some(display) = cx
            .displays()
            .into_iter()
            .find(|d| d.bounds().contains(&center))
        else {
            return WindowBounds::centered(None, size(px(940.), px(640.)), cx);
        };
        let screen = display.bounds();
        bounds.size.width = bounds.size.width.max(px(455.)).min(screen.size.width);
        bounds.size.height = bounds.size.height.max(px(420.)).min(screen.size.height);
        bounds.origin.x = bounds
            .left()
            .clamp(screen.left(), screen.right() - bounds.size.width);
        bounds.origin.y = bounds
            .top()
            .clamp(screen.top(), screen.bottom() - bounds.size.height);
        if self.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::app) struct Frame {
    pub(super) placement: Placement,
    pub(super) tabs: Vec<Group>,
    pub(super) active: usize,
}

impl Frame {
    pub(super) fn capture(view: &Workspace, placement: Placement, cx: &App) -> Option<Self> {
        let mut tabs = Vec::new();
        let mut active = 0;
        for (i, task) in view.tabs.iter().enumerate() {
            // Sessions follow the leaves in display order.
            let mut sessions = task.sessions.iter();
            let Some(tree) = task.snapshot(|id| {
                let session = sessions.next().unwrap();
                debug_assert_eq!(session.id(), id);
                Leaf::capture(session, id == task.current().id(), cx)
            }) else {
                continue;
            };
            if i <= view.active {
                active = tabs.len();
            }
            tabs.push(Group {
                tree,
                panels: task.panels,
                restore: task.restore,
            });
        }
        (!tabs.is_empty()).then_some(Self {
            placement,
            tabs,
            active,
        })
    }

    pub(super) fn count(&self) -> usize {
        let mut count = 0;
        for tab in &self.tabs {
            tab.tree.visit(|_| count += 1);
        }
        count
    }
}

pub(in crate::app) fn load(directory: &Path) -> anyhow::Result<Vec<Frame>> {
    let mut frames: Vec<Frame> = preferences::read(directory, FILE)?;
    for frame in &mut frames {
        anyhow::ensure!(frame.active < frame.tabs.len(), "无效的活动标签");
        for tab in &mut frame.tabs {
            tab.panels.validate()?;
            if let Some(restore) = &mut tab.restore {
                restore.validate()?;
            }
        }
    }
    Ok(frames)
}
