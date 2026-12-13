use gpui_kit::{
    component::{
        ActiveTheme, Sizable,
        button::Button,
        label::Label,
        tab::{Tab, TabBar},
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    FilterConnections, NewCmd, NewPowerShell, Shell, pane::Pane, profile_menu::Profile,
    saved::SavedView,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LandingSection {
    Saved,
    Manual,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LandingMode {
    Manual,
    Sidebar,
    Sections,
    Edit,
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
        let label = Label::new(name).id(name).text_sm();
        if self == Self::Stacked {
            div().flex().flex_col().gap_1().child(label).child(control)
        } else {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(rems(7.)).child(label))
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
                self.dismiss_saved_prompt(window, cx);
                self.saved_list.focus_filter(window, cx);
            }
            LandingSection::Manual => {
                self.saved_list.clear_selection();
                self.saved_view = SavedView::List;
                window.focus(&self.form.host.focus_handle(cx), cx);
            }
        }
        cx.notify();
    }

    fn local_launchers(compact: bool, cx: &App) -> Div {
        let choices: [(Shell, &str, &dyn Action); 2] = [
            (Shell::PowerShell, "start-powershell", &NewPowerShell),
            (Shell::Cmd, "start-cmd", &NewCmd),
        ];
        let buttons =
            div()
                .flex()
                .items_center()
                .gap_2()
                .children(choices.map(|(shell, id, action)| {
                    Button::new(id)
                        .when_else(compact, |button| button.small(), |button| button.flex_1())
                        .icon(Profile::Local(shell).icon(cx))
                        .label(shell.name())
                        .on_click(move |_, window, cx| {
                            window.dispatch_action(action.boxed_clone(), cx)
                        })
                }));
        div()
            .flex()
            .gap_2()
            .when_else(
                compact,
                |group| group.items_center(),
                |group| group.flex_col(),
            )
            .child(
                Label::new("本机终端")
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(cx.theme().muted_foreground),
            )
            .child(buttons)
    }

    fn sections(&self, layout: LoginLayout, cx: &mut Context<Self>) -> TabBar {
        let busy = self.pending.is_some();
        TabBar::new("landing-sections")
            .segmented()
            .when(layout == LoginLayout::Compact, |tabs| tabs.small())
            .selected_index(usize::from(self.landing_section == LandingSection::Manual))
            .child(Tab::new().label("已保存的连接").flex_1().disabled(busy))
            .child(
                Tab::new()
                    .label(if self.purpose == crate::app::pane::Purpose::Sftp {
                        "新建 SFTP"
                    } else {
                        "新建 SSH"
                    })
                    .flex_1()
                    .disabled(busy),
            )
            .on_click(cx.listener(|pane, index: &usize, window, cx| {
                let section = if *index == 0 {
                    LandingSection::Saved
                } else {
                    LandingSection::Manual
                };
                pane.show_section(section, window, cx);
            }))
    }

    pub(super) fn landing_content(
        &self,
        layout: LoginLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mode = if self.editing_connection() || matches!(self.saved_view, SavedView::Edit(_)) {
            LandingMode::Edit
        } else if self.sectioned_landing(window) {
            LandingMode::Sections
        } else if Self::narrow(window) {
            LandingMode::Manual
        } else {
            LandingMode::Sidebar
        };
        let main = if let SavedView::Open(login) = &self.saved_view {
            if mode != LandingMode::Sidebar && self.saved_list.panel.contains_focused(window, cx) {
                self.focus_content(window, cx);
            }
            self.saved_prompt(login, cx).into_any_element()
        } else {
            self.landing_form(layout, mode, window, cx)
                .into_any_element()
        };
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .when(
                matches!(mode, LandingMode::Sidebar | LandingMode::Sections)
                    && self.saved_list.has_entries()
                    && self.pending.is_none(),
                |page| {
                    page.key_context("ConnectionLanding").on_action(cx.listener(
                        |pane, _: &FilterConnections, window, cx| {
                            pane.show_section(LandingSection::Saved, window, cx)
                        },
                    ))
                },
            )
            .when(mode == LandingMode::Sidebar, |page| {
                page.child(
                    div()
                        .w(relative(0.36))
                        .min_w(px(304.))
                        .max_w(px(384.))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .m_2()
                        .mr_0()
                        .bg(cx.theme().tokens.sidebar)
                        .rounded(cx.theme().radius_lg)
                        .border_1()
                        .border_color(cx.theme().sidebar_border)
                        .overflow_hidden()
                        .pt_2()
                        .child(self.catalog(true, window, cx))
                        .child(
                            div()
                                .flex_shrink_0()
                                .border_t_1()
                                .border_color(cx.theme().sidebar_border)
                                .p_3()
                                .child(Self::local_launchers(false, cx)),
                        ),
                )
            })
            .child(main)
    }

    fn landing_form(
        &self,
        layout: LoginLayout,
        mode: LandingMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let sectioned = mode == LandingMode::Sections;
        let show_list = sectioned && self.landing_section == LandingSection::Saved;
        if show_list && self.form.contains_focus(window, cx) {
            self.saved_list.focus_filter(window, cx);
        }
        let compact = layout != LoginLayout::Stacked;
        let column = div()
            .w_full()
            .max_w(px(448.))
            .flex()
            .flex_col()
            .when_else(compact, |page| page.gap_2(), |page| page.gap_4())
            .when(
                matches!(mode, LandingMode::Manual | LandingMode::Sections),
                |page| page.child(Self::local_launchers(compact || sectioned, cx)),
            )
            .when(sectioned, |page| page.child(self.sections(layout, cx)));
        let content = if show_list {
            column
                .flex_1()
                .min_h_0()
                .child(self.catalog(false, window, cx))
        } else {
            column.child(self.form_fields(layout, !sectioned, window, cx))
        };
        let main = div()
            .when_else(show_list, |page| page.h_full(), |page| page.min_h_full())
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px_6()
            .when_else(compact, |page| page.py_3(), |page| page.py_5())
            .when(
                matches!(mode, LandingMode::Edit | LandingMode::Sidebar),
                |page| page.justify_center(),
            )
            .child(content);
        div()
            .id("connect-scroll")
            .flex_1()
            .min_w_0()
            .when(!show_list, |page| page.overflow_y_scroll())
            .child(main)
    }
}
