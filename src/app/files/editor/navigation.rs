use std::cell::Cell;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        dialog::DialogEntrance,
        input::{Input, InputState, RopeExt},
        label::Label,
    },
    prelude::FluentBuilder,
};

use super::*;

pub(super) struct Position(Entity<EditorState>);

impl Position {
    pub(super) fn track(
        input: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let mut previous = input.read(cx).cursor();
            let mut active = None;
            cx.observe_in(input, window, move |_, input, window, cx| {
                let state = input.read(cx);
                let search = state.search_session();
                let matcher = &search.matcher;
                let found = matcher
                    .current()
                    .filter(|_| search.open)
                    .map(|i| matcher.matched_ranges()[i].clone());
                // Kit highlights the first result without revealing it. Leave focus
                // in the query field and never chase matches while editing the body.
                if found != active && search.open && !state.focus_handle(cx).is_focused(window) {
                    let selection = found.clone().or_else(|| {
                        active
                            .take()
                            .filter(|r| *r == state.selected_range())
                            .map(|r| r.start..r.start)
                    });
                    if let Some(range) = selection {
                        input.update(cx, |state, cx| state.set_selected_range(range, cx));
                    }
                }
                active = found;
                let offset = input.read(cx).cursor();
                if offset != previous {
                    previous = offset;
                    cx.notify();
                }
            })
            .detach();
            Self(input.clone())
        })
    }
}

impl Render for Position {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.0.clone();
        let pos = input.read(cx).cursor_position();
        let text: SharedString = format!("行 {}，列 {}", pos.line + 1, pos.character + 1).into();
        Button::new("cursor-position")
            .ghost()
            .xsmall()
            .label(text.clone())
            .accessibility_label(text)
            .tooltip("转到行 · Ctrl+G")
            .on_click(move |_, window, cx| open(&input, window, cx))
    }
}

pub(super) fn open(input: &Entity<EditorState>, window: &mut Window, cx: &mut App) {
    let pos = input.read(cx).cursor_position();
    if input.read(cx).search_session().open {
        input.update(cx, |state, cx| state.close_search(cx));
    }
    input.focus_handle(cx).focus(window, cx);
    let field = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("行号或行号:列号")
            .default_value(format!("{}:{}", pos.line + 1, pos.character + 1))
    });
    let jump = cx.new(|cx: &mut Context<Jump>| {
        cx.subscribe(&field, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) && this.error.take().is_some() {
                cx.notify();
            }
        })
        .detach();
        Jump {
            input: input.clone(),
            field: field.clone(),
            error: None,
        }
    });
    let opening = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if opening.replace(false) {
            field.update(cx, |field, cx| {
                field.focus(window, cx);
                field.select_all(window, cx);
            });
        }
        let target = jump.clone();
        dialog
            .close_button(false)
            .on_ok(move |_, window, cx| target.update(cx, |jump, cx| jump.submit(window, cx)))
            .overlay(false)
            .entrance(DialogEntrance::FadeSlide)
            .margin_top(px(76.))
            .w(px(320.))
            .min_h_0()
            .p_2()
            .child(jump.clone())
    });
}

struct Jump {
    input: Entity<EditorState>,
    field: Entity<InputState>,
    error: Option<SharedString>,
}

impl Jump {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let value = self.field.read(cx).value();
        match location::target(&value, self.input.read(cx).text()) {
            Ok(target) => {
                self.input.update(cx, |state, cx| {
                    state.set_cursor_position(target, window, cx)
                });
                true
            }
            Err(error) => {
                self.error = Some(error);
                self.field.focus_handle(cx).focus(window, cx);
                cx.notify();
                false
            }
        }
    }
}

impl Render for Jump {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lines = self.input.read(cx).text().lines_len();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Input::new(&self.field).aria_label("转到行").suffix(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("共 {lines} 行")),
                        ),
                    )
                    .child(
                        Button::new("go")
                            .ghost()
                            .icon(IconName::ArrowRight)
                            .accessibility_label("跳转")
                            .tooltip("跳转 · Enter")
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.submit(window, cx) {
                                    window.close_dialog(cx);
                                }
                            })),
                    ),
            )
            .when_some(self.error.clone(), |body, error| {
                body.child(Label::new(error).text_xs().text_color(cx.theme().danger))
            })
    }
}
