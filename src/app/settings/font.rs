use gpui_kit::{
    AppContext, Context, Div, Entity, ParentElement, Styled, Subscription, Window,
    component::{
        Disableable, Sizable,
        button::Button,
        input::{InputEvent, InputState, NumberInput},
    },
    div, px,
};
use serde::{Deserialize, Serialize};

use super::{Preferences, SavedConnections, Workspace, change, preferences};

const MIN: i32 = 8;
const MAX: i32 = 48;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "i32")]
pub(in crate::app) struct FontSize(i32);

impl FontSize {
    pub(in crate::app) const DEFAULT: Self = Self(15);

    pub(in crate::app) fn value(self) -> i32 {
        self.0
    }
}

impl From<i32> for FontSize {
    fn from(value: i32) -> Self {
        Self(value.clamp(MIN, MAX))
    }
}

pub(super) struct Control {
    field: Entity<InputState>,
    _events: [Subscription; 2],
}

impl Control {
    pub(super) fn new(
        saved: &Entity<SavedConnections>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let mut current = preferences(cx).font_size;
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(current.0.to_string())
                .min(MIN.into())
                .max(MAX.into())
                .validate(|s, _| s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit()))
        });
        let saved = saved.clone();
        let edited = cx.subscribe_in(&field, window, move |_, field, event, window, cx| {
            let commit = matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. });
            if !commit && !matches!(event, InputEvent::Change) {
                return;
            }
            let text = field.read(cx).value();
            let old = preferences(cx).font_size;
            let value = text.parse::<i32>().unwrap_or(old.0);
            if !commit && !(MIN..=MAX).contains(&value) {
                return;
            }
            let size = FontSize::from(value);
            if commit {
                let normalized = size.0.to_string();
                if text.as_ref() != normalized {
                    field.update(cx, |input, cx| input.set_value(normalized, window, cx));
                }
            }
            if size != old {
                change(&saved, window, cx, |prefs| prefs.font_size = size);
            } else if commit {
                // Kit can clamp on blur without changing the preference or repainting the dialog.
                window.refresh();
            }
        });
        // A second settings window and the reset button share this preference.
        let input = field.clone();
        let synced = cx.observe_global_in::<Preferences>(window, move |_, window, cx| {
            let size = preferences(cx).font_size;
            if current != size {
                current = size;
                if input.read(cx).value().parse::<i32>() != Ok(size.0) {
                    input.update(cx, |input, cx| {
                        input.set_value(size.0.to_string(), window, cx)
                    });
                }
            }
        });
        Self {
            field,
            _events: [edited, synced],
        }
    }

    pub(super) fn view(&self, saved: &Entity<SavedConnections>, size: FontSize) -> Div {
        let saved = saved.clone();
        div()
            .flex()
            .items_center()
            .gap_2()
            .w(px(196.))
            .child(
                div().flex_1().min_w_0().child(
                    NumberInput::new(&self.field)
                        .small()
                        .accessibility_label("默认字号"),
                ),
            )
            .child(
                Button::new("reset-font-size")
                    .small()
                    .label("重置")
                    .accessibility_label("恢复默认字号")
                    .disabled(size == FontSize::DEFAULT)
                    .on_click(move |_, window, cx| {
                        change(&saved, window, cx, |prefs| {
                            prefs.font_size = FontSize::DEFAULT
                        });
                    }),
            )
    }
}
