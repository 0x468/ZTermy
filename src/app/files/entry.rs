use std::rc::Rc;

use gpui_kit::{
    component::{
        ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable,
        button::{Button, ButtonVariants},
    },
    *,
};

// Kit buttons have an ID but only expose InteractiveElement. Register the
// Invoke action on the button itself so GPUI won't simulate a single click.
struct EntryButton(Button);

impl InteractiveElement for EntryButton {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.0.interactivity()
    }
}

impl StatefulInteractiveElement for EntryButton {}

pub(super) fn bind(
    button: Button,
    enabled: bool,
    window: &Window,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    if !enabled {
        return button.disabled(true);
    }
    if !window.is_a11y_active() {
        return button.on_click(click);
    }
    let click = Rc::new(click);
    let invoke = click.clone();
    EntryButton(button.on_click(move |event, window, cx| click(event, window, cx)))
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            invoke(&ClickEvent::default(), window, cx);
        })
        .0
}

// Windows counts clicks at the same position across modifiers and directory
// changes. Pair only two plain clicks on the same path, consuming each pair.
#[derive(Default)]
pub(super) struct Clicks<T>(Option<(usize, T)>);

impl<T: Eq> Clicks<T> {
    pub(super) fn activates(&mut self, event: &ClickEvent, target: T, cx: &App) -> bool {
        let previous = self.0.take();
        if event.is_keyboard() {
            return true;
        }
        if event.modifiers() != Modifiers::default() {
            return false;
        }
        let count = event.click_count();
        if crate::app::settings::preferences(cx).single_click {
            return count == 1;
        }
        if previous.is_some_and(|(last, path)| last + 1 == count && path == target) {
            return true;
        }
        self.0 = Some((count, target));
        false
    }
}

pub(super) fn parent_row(
    name: &'static str,
    focus: &FocusHandle,
    enabled: bool,
    open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    window: &Window,
    cx: &App,
) -> Div {
    let button = Button::new(name)
        .small()
        .ghost()
        .w_full()
        .h(px(30.))
        .px_2()
        .track_focus(focus)
        .selected(focus.is_focused(window))
        .accessibility_label(name)
        .tooltip("上一级 · Alt+↑")
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(IconName::ArrowUp)
                        .small()
                        .text_color(cx.theme().muted_foreground),
                )
                .child(".."),
        );
    div()
        .pl_2()
        .pr_4()
        .flex_none()
        .child(bind(button, enabled, window, open))
}
