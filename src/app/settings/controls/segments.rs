use gpui_kit::{
    base::spring,
    component::{
        ActiveTheme, Selectable, Sizable,
        button::{Button, ButtonGroup, ButtonVariants},
    },
    prelude::FluentBuilder,
    *,
};

use super::{Preferences, SavedConnections, change};

pub(super) fn choices<T: Copy + PartialEq + 'static>(
    id: &'static str,
    width: Pixels,
    saved: &Entity<SavedConnections>,
    choices: impl IntoIterator<Item = (&'static str, T)>,
    selected: T,
    set: fn(&mut Preferences, T),
) -> AnyElement {
    let buttons = choices
        .into_iter()
        .map(|(label, value)| (Button::new(label).label(label), value));
    button_choices(id, width, saved, buttons, selected, set)
}

pub(super) fn button_choices<T: Copy + PartialEq + 'static>(
    id: &'static str,
    width: Pixels,
    saved: &Entity<SavedConnections>,
    choices: impl IntoIterator<Item = (Button, T)>,
    selected: T,
    set: impl Fn(&mut Preferences, T) + Copy + 'static,
) -> AnyElement {
    let buttons = choices
        .into_iter()
        .map(|(button, value)| {
            let saved = saved.clone();
            button
                .selected(value == selected)
                .on_click(move |_, window, cx| {
                    change(&saved, window, cx, |prefs| set(prefs, value));
                })
        })
        .collect();
    Segments { id, width, buttons }.into_any_element()
}

#[derive(IntoElement)]
struct Segments {
    id: &'static str,
    width: Pixels,
    buttons: Vec<Button>,
}

impl RenderOnce for Segments {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let selected = self
            .buttons
            .iter()
            .position(Selectable::is_selected)
            .expect("a setting always has a selected value");
        let inset = px(2.);
        let cell = (self.width - inset * 2.) / self.buttons.len() as f32;
        // The Kit tab indicator's spring, scoped to the current layout so resizing
        // never animates a preference change. Buttons keep their own focus and toggle state.
        let offset = spring(
            ((self.id, usize::from(self.width)), "selection"),
            cell * selected,
            cx.theme().motion_tokens().spring_move,
            window,
            cx,
        );
        let theme = cx.theme();
        div()
            .relative()
            .flex_none()
            .w(self.width)
            .p(inset)
            .rounded(theme.radius_lg)
            .bg(theme.tab_bar)
            .child(
                div()
                    .absolute()
                    .top(inset)
                    .left(inset + offset)
                    .h_6()
                    .w(cell)
                    .rounded(theme.radius)
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.input),
            )
            .child(ButtonGroup::new(self.id).small().ghost().children(
                self.buttons.into_iter().map(|button| {
                    let active = button.is_selected();
                    button.w(cell).px_0p5().when(active, |button| {
                        button.bg(theme.transparent).text_color(theme.primary)
                    })
                }),
            ))
    }
}
