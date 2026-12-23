use gpui_kit::{
    component::{
        ActiveTheme, Icon, IconName, Sizable, blue,
        button::{Button, ButtonVariants},
        popover::Popover,
        violet,
    },
    *,
};

use super::{ChooseProfile, NewCmd, NewPowerShell, NewSftp, NewTab, NewWsl, OpenMenu, Shell};

const CONTEXT: &str = "ProfileMenu";

#[derive(Clone, Copy)]
pub(super) enum Profile {
    Connect,
    Ssh,
    Sftp,
    Local(Shell),
}

impl Profile {
    pub fn icon(self, cx: &App) -> Icon {
        self.icon_on(cx.theme().is_dark(), cx.theme().muted_foreground)
    }

    pub fn icon_on(self, dark: bool, muted: Hsla) -> Icon {
        use gpui_kit::assets::IconName;
        let shade = if dark { 400 } else { 700 };
        let (icon, color) = match self {
            Self::Connect => (IconName::ServerPlus, muted),
            Self::Sftp => (IconName::Folder, violet(shade)),
            Self::Ssh => (IconName::Server, violet(shade)),
            Self::Local(Shell::Pwsh) => (IconName::Terminal, blue(shade)),
            Self::Local(Shell::Wsl) => (IconName::Terminal, violet(shade)),
            Self::Local(Shell::Cmd) => (IconName::SquareTerminal, muted),
        };
        Icon::new(icon).small().text_color(color)
    }

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Sftp => "sftp",
            Self::Connect | Self::Ssh => "ssh",
            Self::Local(Shell::Cmd) => "cmd.exe",
            Self::Local(Shell::Wsl) => "wsl",
            Self::Local(Shell::Pwsh) => "pwsh",
        }
    }
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
struct LeaveProfileMenu {
    backward: bool,
}

pub(super) struct ProfileMenu {
    trigger: FocusHandle,
    items: [FocusHandle; 5],
}

impl ProfileMenu {
    pub(super) fn bind_keys(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("tab", LeaveProfileMenu { backward: false }, Some(CONTEXT)),
            KeyBinding::new(
                "shift-tab",
                LeaveProfileMenu { backward: true },
                Some(CONTEXT),
            ),
        ]);
    }

    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            trigger: cx.focus_handle(),
            items: std::array::from_fn(|_| cx.focus_handle()),
        }
    }

    pub(super) fn open(&self, window: &mut Window, cx: &mut App) {
        self.trigger
            .dispatch_action(&base::actions::Confirm { secondary: false }, window, cx);
    }

    pub(super) fn render(&self, owner: &FocusHandle) -> Popover {
        let open = owner.clone();
        let owner = owner.clone();
        let trigger = self.trigger.clone();
        let items = self.items.clone();
        Popover::new("terminal-profiles")
            .anchor(Anchor::TopRight)
            .track_focus(&items[0])
            .p_1()
            .trigger(
                Button::new("tab-profiles")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronDown)
                    .accessibility_label("选择终端类型")
                    .tooltip("选择终端类型 · Ctrl+Shift+Space")
                    .track_focus(&self.trigger)
                    .capture_any_mouse_down(|_, window, _| window.prevent_default())
                    .on_click(move |event, window, cx| {
                        // The popover already opens on mouse-down.
                        if !matches!(event, ClickEvent::Mouse(_)) {
                            open.dispatch_action(&ChooseProfile, window, cx);
                        }
                    }),
            )
            .content(move |_, _, cx| {
                let navigation = items.clone();
                let trigger = trigger.clone();
                let mut menu = div()
                    .id("profile-list")
                    .key_context(CONTEXT)
                    .role(Role::Menu)
                    .aria_label("终端类型")
                    .w(px(154.))
                    .flex()
                    .flex_col()
                    .on_action(cx.listener(|popover, _: &OpenMenu, window, cx| {
                        popover.dismiss(window, cx);
                        cx.propagate();
                    }))
                    .on_action(cx.listener(
                        move |popover, action: &LeaveProfileMenu, window, cx| {
                            popover.dismiss(window, cx);
                            trigger.focus(window, cx);
                            if action.backward {
                                window.focus_prev(cx);
                            } else {
                                window.focus_next(cx);
                            }
                        },
                    ))
                    .capture_key_down(move |event, window, cx| {
                        let Some(current) =
                            navigation.iter().position(|item| item.is_focused(window))
                        else {
                            return;
                        };
                        let len = navigation.len();
                        let next = match event.keystroke.key.as_str() {
                            "up" => (current + len - 1) % len,
                            "down" => (current + 1) % len,
                            "home" => 0,
                            "end" => len - 1,
                            _ => return,
                        };
                        window.focus(&navigation[next], cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    });
                let choices: [(Profile, Box<dyn Action>); 5] = [
                    (Profile::Local(Shell::Pwsh), Box::new(NewPowerShell)),
                    (Profile::Local(Shell::Cmd), Box::new(NewCmd)),
                    (Profile::Local(Shell::Wsl), Box::new(NewWsl)),
                    (Profile::Connect, Box::new(NewTab)),
                    (Profile::Sftp, Box::new(NewSftp)),
                ];
                for (index, (profile, action)) in choices.into_iter().enumerate() {
                    let label = match profile {
                        Profile::Local(shell) => shell.name(),
                        Profile::Sftp => "SFTP 连接",
                        Profile::Connect | Profile::Ssh => {
                            menu = menu.child(div().h(px(1.)).my_1().bg(cx.theme().border));
                            "SSH 连接"
                        }
                    };
                    let owner = owner.clone();
                    menu = menu.child(
                        Button::new(("profile-choice", index))
                            .ghost()
                            .small()
                            .w_full()
                            .role(Role::MenuItem)
                            .accessibility_label(label)
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(profile.icon(cx))
                                    .child(label),
                            )
                            .track_focus(&items[index])
                            .on_click(cx.listener(move |popover, _, window, cx| {
                                popover.dismiss(window, cx);
                                owner.dispatch_action(action.as_ref(), window, cx);
                            })),
                    );
                }
                menu
            })
    }
}
