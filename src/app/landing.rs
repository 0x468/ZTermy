use gpui_kit::{
    component::{
        ActiveTheme, IconName, Sizable,
        button::Button,
        label::Label,
        tab::{Tab, TabBar},
    },
    prelude::FluentBuilder,
    *,
};

use super::{FilterConnections, NewCmd, NewPowerShell, Shell, pane::Pane, saved::SavedView};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LandingSection {
    Saved,
    Manual,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LoginLayout {
    Stacked,
    Inline,
    Compact,
}

impl LoginLayout {
    pub(super) fn for_window(window: &Window) -> Self {
        // Reserve space for a key, expanded terminal options and a failed attempt.
        let height = window.viewport_size().height;
        if height < px(500.) {
            Self::Compact
        } else if height < px(640.) {
            Self::Inline
        } else {
            Self::Stacked
        }
    }

    pub(super) fn field(self, name: &'static str, control: impl IntoElement) -> Div {
        let label = Label::new(name).id(name);
        if self == Self::Stacked {
            div().flex().flex_col().gap_1().child(label).child(control)
        } else {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(rems(7.)).child(label.text_sm()))
                .child(div().flex_1().min_w_0().child(control))
        }
    }
}

impl Pane {
    pub(super) fn sectioned_landing(&self, window: &Window) -> bool {
        Self::narrow(window) && self.saved_list.has_entries()
    }

    fn show_section(
        &mut self,
        section: LandingSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.landing_section = section;
        match section {
            LandingSection::Saved => {
                self.saved_list.focus_filter(window, cx);
            }
            LandingSection::Manual => {
                self.saved_view = SavedView::List(None);
                window.focus(&self.form.host.focus_handle(cx), cx);
            }
        }
        cx.notify();
    }

    fn local_launchers(&self, layout: LoginLayout, cx: &App) -> Div {
        let choices: [(Shell, &str, &dyn Action); 2] = [
            (Shell::PowerShell, "start-powershell", &NewPowerShell),
            (Shell::Cmd, "start-cmd", &NewCmd),
        ];
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .when_else(
                layout == LoginLayout::Stacked,
                |bar| bar.pb_4(),
                |bar| bar.pb_2(),
            )
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Label::new("本机终端")
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .mr_1(),
            )
            .children(choices.map(|(shell, id, action)| {
                Button::new(id)
                    .small()
                    .icon(IconName::SquareTerminal)
                    .label(shell.name())
                    .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
            }))
    }

    pub(super) fn landing_content(
        &self,
        layout: LoginLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if !matches!(self.saved_view, SavedView::List(_)) || self.editing_connection() {
            return self.form_fields(layout, true, window, cx);
        }
        let has_saved = self.saved_list.has_entries();
        let sectioned = self.sectioned_landing(window);
        let columns = has_saved && !sectioned;
        let manual = self.landing_section == LandingSection::Manual;
        if sectioned && !manual && self.form.contains_focus(window, cx) {
            self.saved_list.focus_filter(window, cx);
        }

        let mut body = div().flex().when(columns, |body| body.gap_8());
        if has_saved && (!sectioned || !manual) {
            body = body.child(
                div()
                    .when(columns, |col| {
                        col.w(px(304.)).flex_shrink_0().pr_6().border_r_1()
                    })
                    .when(sectioned, |col| col.flex_1().min_w_0())
                    .border_color(cx.theme().border)
                    .child(self.catalog(window, columns, cx)),
            );
        }
        if !sectioned || manual {
            body = body.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.form_fields(layout, !sectioned, window, cx)),
            );
        }

        div()
            .w_full()
            .max_w(px(if columns { 784. } else { 448. }))
            .when(has_saved && self.pending.is_none(), |page| {
                page.key_context("ConnectionLanding").on_action(cx.listener(
                    |pane, _: &FilterConnections, window, cx| {
                        pane.show_section(LandingSection::Saved, window, cx)
                    },
                ))
            })
            .flex()
            .flex_col()
            .when_else(
                layout == LoginLayout::Stacked,
                |page| page.gap_4(),
                |page| page.gap_2(),
            )
            .child(self.local_launchers(layout, cx))
            .when(sectioned, |page| {
                let busy = self.pending.is_some();
                page.child(
                    TabBar::new("landing-sections")
                        .segmented()
                        .when(layout == LoginLayout::Compact, |tabs| tabs.small())
                        .selected_index(usize::from(manual))
                        .child(Tab::new().label("已保存的连接").flex_1().disabled(busy))
                        .child(Tab::new().label("新建 SSH").flex_1().disabled(busy))
                        .on_click(cx.listener(|pane, index: &usize, window, cx| {
                            let section = if *index == 0 {
                                LandingSection::Saved
                            } else {
                                LandingSection::Manual
                            };
                            pane.show_section(section, window, cx);
                        })),
                )
            })
            .child(body)
    }
}
