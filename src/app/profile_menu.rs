use gpui_kit::{
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        popover::Popover,
    },
    *,
};

use super::{ChooseProfile, NewCmd, NewPowerShell, NewTab, Shell};

const CONTEXT: &str = "ProfileMenu";

#[derive(Clone, PartialEq, Action)]
#[action(namespace = ztermy, no_json)]
struct LeaveProfileMenu {
    backward: bool,
}

pub(super) struct ProfileMenu {
    trigger: FocusHandle,
    items: [FocusHandle; 3],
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
                let choices: [(&str, Box<dyn Action>); 3] = [
                    (Shell::PowerShell.name(), Box::new(NewPowerShell)),
                    (Shell::Cmd.name(), Box::new(NewCmd)),
                    ("SSH 连接", Box::new(NewTab)),
                ];
                for (index, (label, action)) in choices.into_iter().enumerate() {
                    if index == 2 {
                        menu = menu.child(div().h(px(1.)).my_1().bg(cx.theme().border));
                    }
                    let owner = owner.clone();
                    menu = menu.child(
                        Button::new(("profile-choice", index))
                            .ghost()
                            .small()
                            .w_full()
                            .role(Role::MenuItem)
                            .accessibility_label(label)
                            .child(div().w_full().child(label))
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
