use gpui_kit::{
    component::{
        ActiveTheme, Icon, Sizable,
        button::Button,
        label::Label,
        tab::{Tab, TabBar},
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    FilterConnections, NewCmd, NewPowerShell, NewWsl, Shell,
    pane::{Pane, Purpose, TabChanged},
    profile_menu::Profile,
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
        let choices: [(Shell, &str, &dyn Action); 3] = [
            (Shell::Pwsh, "start-powershell", &NewPowerShell),
            (Shell::Cmd, "start-cmd", &NewCmd),
            (Shell::Wsl, "start-wsl", &NewWsl),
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

    fn sections(&self, layout: LoginLayout, with_list: bool, cx: &mut Context<Self>) -> TabBar {
        let busy = self.pending.is_some();
        let offset = usize::from(with_list);
        let selected = if with_list && self.landing_section == LandingSection::Saved {
            0
        } else {
            offset + usize::from(self.purpose == Purpose::Sftp)
        };
        let choice = |purpose: Purpose, narrow: &'static str, wide: &'static str| {
            let label = if with_list { narrow } else { wide };
            Tab::new()
                .aria_label(label)
                .flex_1()
                .when(!with_list, |tab| {
                    tab.child(Icon::new(purpose.host_icon()).small().mr_1p5())
                })
                .child(label)
                .disabled(busy || self.restoring.is_some() && purpose != self.purpose)
        };
        TabBar::new("landing-sections")
            .when_else(with_list, |tabs| tabs.segmented(), |tabs| tabs.underline())
            .when(layout == LoginLayout::Compact, |tabs| tabs.small())
            .selected_index(selected)
            .when(with_list, |tabs| {
                tabs.child(Tab::new().label("已保存的连接").flex_1().disabled(busy))
            })
            .child(choice(Purpose::Terminal, "新建 SSH", "SSH 终端"))
            .child(choice(Purpose::Sftp, "新建 SFTP", "SFTP 文件"))
            .on_click(cx.listener(move |pane, index: &usize, window, cx| {
                if *index < offset {
                    pane.show_section(LandingSection::Saved, window, cx);
                    return;
                }
                let purpose = if *index == offset {
                    Purpose::Terminal
                } else {
                    Purpose::Sftp
                };
                if purpose != pane.purpose {
                    pane.purpose = purpose;
                    pane.error = None;
                    cx.emit(TabChanged);
                }
                pane.show_section(LandingSection::Manual, window, cx);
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
        } else if !self.saved_list.has_entries() {
            LandingMode::Manual
        } else if Self::narrow(window) {
            LandingMode::Sections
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
                        .w(relative(0.40))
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
            .when(sectioned, |page| {
                page.child(Self::local_launchers(true, cx))
            })
            .when(mode != LandingMode::Edit, |page| {
                page.child(self.sections(layout, sectioned, cx))
            });
        let content = if show_list {
            column
                .flex_1()
                .min_h_0()
                .child(self.catalog(false, window, cx))
        } else {
            column
                .child(self.form_fields(layout, mode == LandingMode::Edit, window, cx))
                .when(mode == LandingMode::Manual, |page| {
                    page.child(
                        div()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .when_else(compact, |v| v.pt_2(), |v| v.pt_4())
                            .child(Self::local_launchers(compact, cx)),
                    )
                })
        };
        let main = div()
            .when_else(show_list, |page| page.h_full(), |page| page.min_h_full())
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px_6()
            .when_else(compact, |page| page.py_3(), |page| page.py_5())
            .when(!sectioned, |page| page.justify_center())
            .child(content);
        div()
            .id("connect-scroll")
            .flex_1()
            .min_w_0()
            .when(!show_list, |page| page.overflow_y_scroll())
            .child(main)
    }
}
