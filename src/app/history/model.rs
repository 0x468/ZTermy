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
use super::{Placement, mux::SavedPane};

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mux: Option<Box<SavedPane>>,
}

impl Remote {
    pub(super) fn new(purpose: Purpose, login: &Login) -> Self {
        Self {
            purpose,
            endpoint: login.endpoint.clone(),
            name: login.name.clone(),
            terminal: login.terminal.clone(),
            key: login.key_path().is_some(),
            mux: None,
        }
    }

    pub fn resume_target(&self, login: &Login) -> Option<SavedPane> {
        let target = self.mux.as_deref()?;
        (self.purpose == Purpose::Terminal
            && login.terminal.mux == self.terminal.mux
            && login.same_account(&self.form()))
        .then(|| target.clone())
    }

    pub fn form(&self) -> Login {
        Login {
            endpoint: self.endpoint.clone(),
            name: self.name.clone(),
            terminal: self.terminal.clone(),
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
                    let mut remote = Remote::new(pane.purpose, login);
                    if let Some(terminal) = pane.terminal_view() {
                        let term = terminal.read(cx);
                        if let Some(endpoint) = &term.mux {
                            remote.mux = Some(Box::new(SavedPane::new(
                                endpoint.identity,
                                endpoint.pane,
                                term.mux_window.as_ref().map(ToString::to_string),
                            )));
                        }
                    }
                    remote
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

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::app) struct Frame {
    pub(in crate::app) placement: Placement,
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

#[cfg(test)]
mod tests {
    use super::{Authentication, Leaf, Purpose, Remote, SavedPane, SavedTree, Target};
    use gpui_kit::Axis;
    use ztermy::ssh::mux::Identity;

    #[test]
    fn mixed_layout_reconnects_only_its_account_and_original_remote_panes() {
        let mut login = crate::app::saved::test_account("ops");
        login.auth = Authentication::Key {
            path: "private-test-path".into(),
            ask_passphrase: false,
        };
        login.terminal.mux = Some("logs".parse().unwrap());
        let identity = Identity {
            server: 9,
            session: 1,
            created: 300,
        };
        let leaf = |pane, user: &str, focused| {
            let mut remote = Remote::new(Purpose::Terminal, &login);
            remote.endpoint.user = user.to_owned();
            remote.mux = Some(Box::new(SavedPane::new(
                identity,
                pane,
                Some("build".into()),
            )));
            SavedTree::Leaf(Leaf {
                target: Target::Remote(remote),
                custom_name: Some("task".into()),
                number: pane,
                focused,
            })
        };
        let tree = SavedTree::Split {
            axis: Axis::Horizontal,
            ratio: 0.6,
            children: Box::new([
                leaf(7, &login.endpoint.user, false),
                SavedTree::Split {
                    axis: Axis::Vertical,
                    ratio: 0.4,
                    children: Box::new([
                        leaf(7, "another-user", false),
                        leaf(12, &login.endpoint.user, true),
                    ]),
                },
            ]),
        };
        let json = serde_json::to_string(&tree).unwrap();
        assert!(!json.contains("private-test-path"));
        let restored: SavedTree<Leaf> = serde_json::from_str(&json).unwrap();
        assert!(restored == tree);
        let mut matches = Vec::new();
        restored.visit(|leaf| {
            let Target::Remote(remote) = &leaf.target else {
                panic!()
            };
            if let Some(id) = remote.saved_id(&login, identity) {
                matches.push((id, leaf.focused));
            }
            let mut edited = login.clone();
            edited.terminal.mux = Some("other".parse().unwrap());
            assert!(remote.resume_target(&edited).is_none());
        });
        assert_eq!(matches, [(7, false), (12, true)]);
    }

    #[test]
    fn offline_panes_for_one_host_keep_their_own_mux_sessions() {
        let mut login = crate::app::saved::test_account("ops");
        let names = [Some("build"), Some("logs"), None];
        let panes = names.map(|name| {
            login.terminal.mux = name.map(|value| value.parse().unwrap());
            Remote::new(Purpose::Terminal, &login)
        });
        let bytes = serde_json::to_vec(&panes).unwrap();
        let restored: [Remote; 3] = serde_json::from_slice(&bytes).unwrap();
        for (pane, expected) in restored.iter().zip(names) {
            let mux = pane.form().terminal.mux;
            assert_eq!(mux.as_ref().map(|name| name.as_str()), expected);
        }
    }
}
