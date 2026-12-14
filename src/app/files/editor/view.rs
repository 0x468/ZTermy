use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Sizable, TitleBar,
        button::{Button, ButtonVariants},
        clipboard::Clipboard,
        input::{Editor, Position as CursorPosition, RopeExt},
        label::Label,
    },
    prelude::FluentBuilder,
};

use super::*;
use crate::app::theme::text_tooltip;

pub(super) fn new_input(
    text: String,
    location: Option<SourceLocation>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<EditorState> {
    let input = cx.new(|cx| {
        EditorState::new(window, cx)
            .language("text")
            .line_number(true)
            .soft_wrap(false)
            .default_value(text)
    });
    focus_input(&input, location, window, cx);
    input
}

pub(super) fn focus_input(
    input: &Entity<EditorState>,
    location: Option<SourceLocation>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(location) = location else {
        input.focus_handle(cx).focus(window, cx);
        return;
    };
    input.update(cx, |state, cx| {
        if state.search_session().open {
            state.close_search(cx);
        }
        // Kit clamps the character column to the end of this line.
        let row = (location.line - 1).min(state.text().lines_len() as u32 - 1);
        state.set_cursor_position(CursorPosition::new(row, location.column - 1), window, cx);
    });
}

impl RemoteEditor {
    fn visible_draft(&self) -> Option<&Draft> {
        // Kit clears undo history when switched to read-only. Keep the editor
        // state off screen until the replacement is ready.
        if self.busy == Some(Operation::Load) {
            return None;
        }
        self.draft.as_ref().filter(|_| {
            self.local
                .as_ref()
                .is_none_or(|local| local.issue.is_none())
        })
    }

    fn caption(&self, cx: &App) -> impl IntoElement {
        let source = &self.source;
        let caption = div()
            .flex()
            .items_center()
            .h_full()
            .min_w_0()
            .gap_2()
            .when(self.dirty(), |row| {
                row.child(div().rounded_full().size_2().bg(cx.theme().primary))
            })
            .child(div().truncate().text_sm().child(source.name.clone()))
            .child(
                div()
                    .truncate()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(source.host.clone()),
            );
        div()
            .flex_none()
            .child(
                TitleBar::new()
                    .border_b_0()
                    .bg(cx.theme().tokens.tab_bar)
                    .child(caption),
            )
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let location: SharedString = display_path(&self.source.path).into_owned().into();
        let blocked = self.busy.is_some();
        let external = self.program.is_some();
        let unavailable = self.local.as_ref().filter(|local| local.issue.is_some());
        let save = if external { "上传" } else { "保存" };
        div()
            .flex()
            .flex_none()
            .items_center()
            .px_3()
            .py_1()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .id("path")
                    .min_w_0()
                    .flex_1()
                    .text_sm()
                    .truncate()
                    .text_ellipsis_middle()
                    .tooltip(text_tooltip(location.clone()))
                    .child(location),
            )
            .when_some(self.local.as_ref(), |row, local| {
                row.child(
                    Button::new("open")
                        .ghost()
                        .small()
                        .label("重新打开")
                        .tooltip(local.copy.path().display().to_string())
                        .disabled(blocked)
                        .on_click(cx.listener(|editor, _, window, cx| editor.reopen(window, cx))),
                )
            })
            .when_some(unavailable, |row, local| {
                let path = local.copy.path().to_owned();
                row.child(
                    Button::new("reveal")
                        .ghost()
                        .small()
                        .label("在文件夹中显示")
                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                )
            })
            .when_some(self.visible_draft(), |row, draft| {
                let input = draft.input.clone();
                row.child(
                    Button::new("find")
                        .ghost()
                        .small()
                        .icon(IconName::Search)
                        .accessibility_label("查找")
                        .tooltip("查找 · Ctrl+F")
                        .on_click(move |_, _, cx| {
                            input.update(cx, |state, cx| state.open_search(false, cx));
                        }),
                )
                .child(
                    Button::new("export")
                        .ghost()
                        .small()
                        .label("另存到本机…")
                        .disabled(blocked)
                        .on_click(cx.listener(|editor, _, window, cx| editor.export(window, cx))),
                )
            })
            .child(
                Button::new("save")
                    .small()
                    .primary()
                    .label(save)
                    .tooltip(if external {
                        "确认上传"
                    } else {
                        "保存 · Ctrl+S"
                    })
                    .disabled(!self.can_save())
                    .on_click(cx.listener(|editor, _, window, cx| editor.save(false, window, cx))),
            )
    }

    fn status(&self, cx: &App) -> impl IntoElement {
        let status = self
            .busy
            .map(Operation::label)
            .unwrap_or_else(|| match self.program {
                Some(_)
                    if self
                        .local
                        .as_ref()
                        .is_some_and(|local| local.issue.is_some()) =>
                {
                    "无法预览"
                }
                Some(_) if self.dirty() => "本机副本已更改，是否上传？",
                Some(program) => program.label(),
                None if self.dirty() => "未保存",
                None => "",
            });
        div()
            .flex()
            .flex_none()
            .items_center()
            .px_3()
            .py_1()
            .gap_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(div().flex_1().child(status))
            .when_some(self.visible_draft(), |row, draft| {
                row.child(draft.position.clone())
                    .child(draft.format.encoding())
                    .child(draft.format.ending())
            })
    }
}

impl Render for RemoteEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let unreadable = self.local.as_ref().and_then(|local| local.issue.clone());
        let issue = self.error.clone().or(unreadable);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .key_context("RemoteEditor")
            .track_focus(&self.focus)
            .on_action(cx.listener(|editor, _: &GoToLine, window, cx| {
                if let Some(draft) = editor.visible_draft() {
                    navigation::open(&draft.input, window, cx);
                }
            }))
            .on_action(cx.listener(|editor, _: &SaveRemote, window, cx| {
                if editor.program.is_none() {
                    editor.save(false, window, cx)
                }
            }))
            .on_action(cx.listener(|editor, _: &CloseRemote, window, cx| {
                if editor.should_close(window, cx) {
                    window.remove_window()
                }
            }))
            .child(self.caption(cx))
            .child(self.toolbar(cx))
            .when_some(issue, |root, message| {
                root.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .overflow_hidden()
                                .child(Label::new(message).text_sm().text_color(cx.theme().danger))
                                .when_some(self.staging.as_ref(), |group, staging| {
                                    let path: SharedString =
                                        staging.display_path().into_owned().into();
                                    group.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .id("staging-path")
                                                    .min_w_0()
                                                    .flex_1()
                                                    .truncate()
                                                    .text_ellipsis_middle()
                                                    .text_xs()
                                                    .tooltip(text_tooltip(path.clone()))
                                                    .child(path),
                                            )
                                            .when_some(staging.path.to_str().ok(), |row, value| {
                                                row.child(
                                                    Clipboard::new("copy-staging")
                                                        .value(value.to_owned())
                                                        .tooltip("复制暂存路径")
                                                        .accessibility_label("复制暂存路径"),
                                                )
                                            }),
                                    )
                                }),
                        )
                        .when(self.local.is_none(), |row| {
                            row.child(
                                Button::new("reload")
                                    .small()
                                    .label("重新载入")
                                    .disabled(self.busy.is_some())
                                    .on_click(cx.listener(|editor, _, window, cx| {
                                        if editor.dirty() {
                                            editor.confirm(true, window, cx);
                                        } else {
                                            editor.load(window, cx);
                                        }
                                    })),
                            )
                        }),
                )
            })
            .child(div().flex_1().min_h_0().overflow_hidden().when_some(
                self.visible_draft(),
                |body, draft| {
                    body.child(
                        Editor::new(&draft.input)
                            .appearance(false)
                            .bordered(false)
                            .readonly(self.program.is_some())
                            .on_paste(|item, window, cx| {
                                if let Some(text) = item.text()
                                    && let Err(error) = text::check_layout(&text)
                                {
                                    window.push_notification(error.to_string(), cx);
                                    return true;
                                }
                                false
                            })
                            .aria_label("远端文本")
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(14.))
                            .size_full(),
                    )
                },
            ))
            .child(self.status(cx))
    }
}
