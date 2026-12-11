use gpui_kit::{
    component::{ActiveTheme, IconName, button::Button, label::Label},
    prelude::FluentBuilder,
    *,
};

use super::{NewCmd, NewPowerShell, Shell, pane::Pane, saved::SavedView};

impl Pane {
    pub(super) fn landing_content(
        &self,
        form: Div,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let form = form.when_some(self.saved_error(cx), |form, error| {
            form.child(self.catalog_error(error, cx))
        });
        if !matches!(self.saved_view, SavedView::List(_)) || self.editing_connection() {
            return form;
        }

        let wide = !Self::narrow(window);
        let heading = cx.theme().typography_tokens().xl;
        let line = cx.theme().border;
        let choices: [(Shell, &str, &dyn Action); 2] = [
            (Shell::PowerShell, "start-powershell", &NewPowerShell),
            (Shell::Cmd, "start-cmd", &NewCmd),
        ];
        let launchers = div()
            .flex()
            .gap_2()
            .when(wide, |row| row.flex_col())
            .children(choices.map(|(shell, id, action)| {
                Button::new(id)
                    .icon(IconName::SquareTerminal)
                    .label(shell.name())
                    .when(wide, |button| button.w_full())
                    .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
            }));

        let shortcuts = div()
            .flex()
            .flex_col()
            .gap_6()
            .when(wide, |col| {
                col.w(px(240.)).flex_shrink_0().pr_6().border_r_1()
            })
            .when(!wide, |col| col.pb_4().border_b_1())
            .border_color(line)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        Label::new("本机终端")
                            .text_size(heading.size)
                            .line_height(heading.line_height)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(launchers),
            )
            .children(self.saved_list(wide, cx));

        div()
            .w_full()
            .flex()
            .when(wide, |body| body.max_w(px(720.)).gap_8())
            .when(!wide, |body| body.max_w(px(448.)).flex_col().gap_5())
            .child(shortcuts)
            .child(div().flex_1().min_w_0().child(form))
    }
}
