use gpui_kit::{
    assets::IconName,
    base::spring,
    component::{
        ActiveTheme, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        kbd::Kbd,
    },
    prelude::FluentBuilder,
    *,
};

use super::{Panel, SECTIONS, Scope, preferences};

const WIDTH: Pixels = px(164.);
const ROW_HEIGHT: f32 = 40.;
const SCOPES: [(Scope, &str, IconName); 4] = [
    (Scope::General, "常规", IconName::SlidersHorizontal),
    (Scope::Terminal, "终端", IconName::SquareTerminal),
    (Scope::Files, "文件管理", IconName::Folder),
    (Scope::Modified, "已修改", IconName::Pencil),
];

impl Panel {
    pub(super) fn header(&self, query: &str, compact: bool, cx: &mut Context<Self>) -> Div {
        let input = Input::new(&self.field)
            .aria_label("搜索设置")
            .prefix(Icon::new(IconName::Search).small())
            .cleanable(true)
            .small()
            .when(!query.trim().is_empty(), |input| {
                let count = self.results(query, preferences(cx)).count();
                input.suffix(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{count} 项")),
                )
            })
            .when(query.is_empty() && !compact, |input| {
                input.suffix(Kbd::label("Ctrl+F"))
            });
        let select = cx.listener(Self::focus_result);
        div()
            .flex_none()
            .flex()
            .items_start()
            .h(px(if compact { 34. } else { 38. }))
            .border_b_1()
            .border_color(cx.theme().border)
            .pr(px(52.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h_5()
                    .w(if compact { px(72.) } else { WIDTH + px(20.) })
                    .pl(if compact { px(16.) } else { px(20.) })
                    .when(!compact, |title| title.child(Icon::new(IconName::Settings))),
            )
            .child(div().flex_1().min_w_0().on_action(select).child(input))
    }

    pub(super) fn navigation(
        &self,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let count = SECTIONS
            .iter()
            .flat_map(|group| group.items)
            .filter(|item| item.modified(preferences(cx)))
            .count();
        let current = SCOPES
            .iter()
            .position(|(scope, ..)| *scope == self.scope)
            .unwrap();
        let offset = spring(
            (("settings-scope", usize::from(compact)), "position"),
            px(current as f32 * ROW_HEIGHT),
            cx.theme().motion_tokens().spring_move,
            window,
            cx,
        );
        let theme = cx.theme();
        let rail = div()
            .absolute()
            .bg(theme.list_active)
            .rounded(theme.radius)
            .when_else(
                compact,
                |rail| {
                    let fraction = 1. / SCOPES.len() as f32;
                    rail.left(relative(f32::from(offset) / ROW_HEIGHT * fraction))
                        .w(relative(fraction))
                        .h_8()
                },
                |rail| {
                    rail.top(offset + px(2.))
                        .w_full()
                        .h(px(ROW_HEIGHT - 4.))
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top_2()
                                .h_5()
                                .w(px(3.))
                                .rounded_full()
                                .bg(theme.primary),
                        )
                },
            );
        let mut menu = div()
            .relative()
            .flex()
            .when(!compact, |menu| menu.flex_col())
            .child(rail);
        for (scope, label, icon) in SCOPES {
            let selected = scope == self.scope;
            let color = if selected {
                cx.theme().primary
            } else {
                cx.theme().foreground
            };
            let button = Button::new(label)
                .ghost()
                .accessibility_label(label)
                .selected(selected)
                .toggled(selected)
                .tab_index(1)
                .px_0()
                .w_full()
                .h(px(if compact { 32. } else { ROW_HEIGHT - 4. }))
                .when(selected, |button| button.bg(cx.theme().transparent))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_sm()
                        .text_color(color)
                        .when(selected, |label| label.font_weight(FontWeight::SEMIBOLD))
                        .when_else(
                            compact,
                            |label| label.justify_center(),
                            |label| label.px_3().child(Icon::new(icon).small()),
                        )
                        .child(label)
                        .when(scope == Scope::Modified && count > 0, |row| {
                            row.when(!compact, |row| row.child(div().flex_1())).child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().primary)
                                    .child(count.to_string()),
                            )
                        }),
                )
                .on_click(cx.listener(move |panel, _, window, cx| {
                    if scope == Scope::Modified {
                        panel.scope = Scope::Modified;
                        panel.scroll.set_offset(Point::default());
                    } else {
                        panel.scope = scope;
                        if !panel.field.read(cx).value().is_empty() {
                            panel.field.update(cx, |field, cx| field.clean(window, cx));
                        }
                        panel.scroll_to(scope);
                    }
                    cx.notify();
                }));
            menu = menu.child(
                div()
                    .when_else(compact, |el| el.flex_1(), |el| el.py(px(2.)))
                    .child(button),
            );
        }
        div()
            .flex_none()
            .bg(cx.theme().sidebar)
            .border_color(cx.theme().border)
            .when_else(
                compact,
                |nav| nav.px_3().py_1().border_b_1(),
                |nav| nav.w(WIDTH).px_3().py_4().border_r_1(),
            )
            .child(menu)
    }
}
