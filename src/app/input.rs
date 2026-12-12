use gpui_kit::{component::input::InputState, *};

pub(super) fn rebind_input(field: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    rebind_input_with(field, window, cx, |field| field);
}

// Kit registers focus, blink and pointer handlers with the creating window.
// Keep the entity so its existing input-event subscribers remain connected.
pub(super) fn rebind_input_with(
    field: &Entity<InputState>,
    window: &mut Window,
    cx: &mut App,
    configure: impl FnOnce(InputState) -> InputState,
) {
    field.update(cx, |state, cx| {
        let selections = state.selections();
        let input = InputState::new(window, cx)
            .placeholder(state.presentation().placeholder().clone())
            .default_value(state.value());
        *state = configure(input);
        state.set_selections(selections, cx);
    });
}
