use std::{cell::Cell, rc::Rc};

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
    let click = move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
        if event.standard_click() {
            click(event, window, cx);
        }
    };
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

// GPUI reports modifiers at release. A user can already have released Ctrl or Shift.
pub(super) fn modifiers(event: &ClickEvent) -> Modifiers {
    match event {
        ClickEvent::Mouse(click) => click.down.modifiers | click.up.modifiers,
        _ => Modifiers::default(),
    }
}

pub(super) struct Clicks<T> {
    last: Rc<Cell<Option<(usize, T)>>>,
    _blur: Subscription,
}

impl<T: Eq + 'static> Clicks<T> {
    pub(super) fn new(panel: &FocusHandle, window: &mut Window, cx: &mut App) -> Self {
        let last = Rc::new(Cell::new(None));
        let blur = last.clone();
        let subscription = window.on_focus_out(panel, cx, move |_, _, _| {
            blur.take();
        });
        Self {
            last,
            _blur: subscription,
        }
    }

    // Windows counts presses at the same position even when a key, another
    // window or a cancelled drag separates them. Only pair uninterrupted clicks.
    pub(super) fn panel(&self) -> Div {
        let keys = self.last.clone();
        let mouse = self.last.clone();
        div()
            .capture_key_down(move |_, _, _| {
                keys.take();
            })
            .capture_any_mouse_down(move |event, _, _| {
                if event.click_count == 1 || event.button != MouseButton::Left {
                    mouse.take();
                }
            })
    }

    pub(super) fn activates(&self, event: &ClickEvent, target: T, cx: &App) -> bool {
        let previous = self.last.take();
        if event.is_keyboard() {
            return true;
        }
        if modifiers(event) != Modifiers::default() {
            return false;
        }
        let count = event.click_count();
        if crate::app::settings::preferences(cx).single_click {
            return count == 1;
        }
        if previous.is_some_and(|(last, path)| last + 1 == count && path == target) {
            return true;
        }
        self.last.set(Some((count, target)));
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
