use gpui_kit::{
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        ActiveTheme, Disableable, Selectable, Sizable,
        button::{Button, ButtonGroup, ButtonVariants},
        kbd::Kbd,
        switch::Switch,
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    APPEARANCES, Preferences, RightClick, SavedConnections, Startup, change, family, font,
};
use crate::app::files::{Program, available_editors};

const CONTROL_WIDTH: f32 = 256.;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Item {
    Appearance,
    Startup,
    Family,
    Font,
    Theme,
    RightClick,
    Clear,
    Copy,
    Exit,
    Keep,
    Open,
    Editor,
}

impl Item {
    fn title(self) -> &'static str {
        match self {
            Self::Appearance => "程序主题",
            Self::Startup => "恢复工作区",
            Self::Family => "终端字体",
            Self::Font => "默认字号",
            Self::Theme => "终端配色",
            Self::RightClick => "右键行为",
            Self::Clear => "手动复制后清除选区",
            Self::Copy => "选中即复制",
            Self::Exit => "会话结束后",
            Self::Keep => "保留终端内容",
            Self::Open => "打开方式",
            Self::Editor => "默认编辑器",
        }
    }

    pub(super) fn matches(self, section: &str, query: &str) -> bool {
        let aliases = match self {
            Self::Appearance => "外观 深色 浅色 跟随系统 theme appearance dark light system",
            Self::Startup => {
                "启动 历史 会话 重启 询问 自动恢复 startup restore session history workspace"
            }
            Self::Family => "等宽 字形 font family monospace typeface",
            Self::Font => "字体大小 缩放 font size zoom",
            Self::RightClick => "鼠标 右击 菜单 复制 粘贴 mouse right click menu copy paste",
            Self::Clear => "右键 选择 取消选中 保留选区 clear copy selection",
            Self::Theme => "主题 外观 跟随程序 始终深色 theme color dark",
            Self::Copy => "剪贴板 选择 选中复制 自动复制 鼠标 copy on select clipboard mouse",
            Self::Exit => "终端 退出 断开 关闭窗格 保留窗格 session exit close disconnect",
            Self::Keep => "会话 退出 断开 输出 历史 缓冲区 keep output history exit scrollback",
            Self::Open => "单击 双击 鼠标 目录 点击 click single double open mouse",
            Self::Editor => "编辑 外部 内置 记事本 f4 vs code vscode notepad editor",
        };
        query.split_whitespace().all(|word| {
            self.title().contains(word) || section.contains(word) || aliases.contains(word)
        })
    }

    fn reset(self, prefs: &mut Preferences) {
        let defaults = Preferences::default();
        match self {
            Self::Appearance => prefs.appearance = defaults.appearance,
            Self::Startup => prefs.startup = defaults.startup,
            Self::Family => prefs.font_family = defaults.font_family,
            Self::Font => prefs.font_size = defaults.font_size,
            Self::RightClick => prefs.right_click = defaults.right_click,
            Self::Clear => prefs.clear_after_copy = defaults.clear_after_copy,
            Self::Theme => prefs.follow_theme = defaults.follow_theme,
            Self::Copy => prefs.copy_on_select = defaults.copy_on_select,
            Self::Exit => prefs.close_on_exit = defaults.close_on_exit,
            Self::Keep => prefs.keep_output = defaults.keep_output,
            Self::Open => prefs.single_click = defaults.single_click,
            Self::Editor => prefs.editor = defaults.editor,
        }
    }

    pub(super) fn modified(self, prefs: &Preferences) -> bool {
        let mut reset = prefs.clone();
        self.reset(&mut reset);
        reset != *prefs
    }

    pub(super) fn row(
        self,
        prefs: &Preferences,
        family: &family::Picker,
        font: &font::Control,
        saved: &Entity<SavedConnections>,
        cx: &App,
    ) -> Div {
        let disabled = self == Self::Keep && prefs.close_on_exit;
        let toggle = |id: &'static str, checked, set: fn(&mut Preferences, bool)| {
            let saved = saved.clone();
            Switch::new(id)
                .small()
                .accessibility_label(self.title())
                .checked(checked)
                .disabled(disabled)
                .on_change(move |checked, window, cx| {
                    change(&saved, window, cx, |prefs| set(prefs, *checked));
                })
                .into_any_element()
        };
        let control = match self {
            Self::Appearance => choices(
                "appearance",
                saved,
                APPEARANCES,
                prefs.appearance,
                |prefs, value| prefs.appearance = value,
            ),
            Self::Startup => choices(
                "startup",
                saved,
                [
                    ("不恢复", Startup::Off),
                    ("询问", Startup::Ask),
                    ("自动恢复", Startup::Restore),
                ],
                prefs.startup,
                |prefs, value| prefs.startup = value,
            ),
            Self::Family => div()
                .w(px(CONTROL_WIDTH))
                .child(family.view())
                .into_any_element(),
            Self::Font => div()
                .id("font-size")
                .test_support()
                .w(px(144.))
                .child(font.view())
                .into_any_element(),
            Self::Theme => choices(
                "terminal-theme",
                saved,
                [("跟随程序", true), ("始终深色", false)],
                prefs.follow_theme,
                |prefs, value| prefs.follow_theme = value,
            ),
            Self::RightClick => choices(
                "right-click",
                saved,
                [
                    ("复制或菜单", RightClick::CopyOrMenu),
                    ("始终菜单", RightClick::Menu),
                    ("复制或粘贴", RightClick::CopyOrPaste),
                ],
                prefs.right_click,
                |prefs, value| prefs.right_click = value,
            ),
            Self::Exit => choices(
                "session-exit",
                saved,
                [("保留窗格", false), ("关闭窗格", true)],
                prefs.close_on_exit,
                |prefs, value| prefs.close_on_exit = value,
            ),
            Self::Open => choices(
                "file-open",
                saved,
                [("双击", false), ("单击", true)],
                prefs.single_click,
                |prefs, value| prefs.single_click = value,
            ),
            Self::Editor => {
                let programs = available_editors(cx);
                let selected = prefs.editor.filter(|p| programs.contains(p));
                choices(
                    "editor",
                    saved,
                    std::iter::once(("内置", None)).chain(
                        programs
                            .iter()
                            .map(|&program| (program.label(), Some(program))),
                    ),
                    selected,
                    |prefs, value: Option<Program>| prefs.editor = value,
                )
            }
            Self::Copy => toggle("copy-on-select", prefs.copy_on_select, |p, v| {
                p.copy_on_select = v
            }),
            Self::Clear => toggle("clear-after-copy", prefs.clear_after_copy, |p, v| {
                p.clear_after_copy = v
            }),
            Self::Keep => toggle("keep-output", !disabled && prefs.keep_output, |p, v| {
                p.keep_output = v
            }),
        };
        div()
            .flex()
            .items_center()
            .h_7()
            .gap_2()
            .text_sm()
            .child(
                div()
                    .when(disabled, |label| {
                        label.text_color(cx.theme().muted_foreground)
                    })
                    .child(self.title()),
            )
            .when(self == Self::Editor, |row| row.child(Kbd::label("F4")))
            .child(div().flex_1())
            .when(self.modified(prefs), |row| {
                let saved = saved.clone();
                let name = match self {
                    Self::Font | Self::Editor => format!("恢复{}", self.title()),
                    _ => format!("重置{}", self.title()),
                };
                row.child(
                    Button::new(("reset-setting", self as usize))
                        .small()
                        .ghost()
                        .icon(IconName::RotateCcw)
                        .accessibility_label(name.clone())
                        .tooltip(name)
                        .tab_index(2)
                        .on_click(move |_, window, cx| {
                            change(&saved, window, cx, |prefs| self.reset(prefs));
                        }),
                )
            })
            .child(control)
    }
}

fn choices<T: Copy + PartialEq + 'static>(
    id: &'static str,
    saved: &Entity<SavedConnections>,
    choices: impl IntoIterator<Item = (&'static str, T)>,
    selected: T,
    set: fn(&mut Preferences, T),
) -> AnyElement {
    ButtonGroup::new(id)
        .small()
        .w(px(CONTROL_WIDTH))
        .children(choices.into_iter().map(|(label, value)| {
            let saved = saved.clone();
            Button::new(label)
                .flex_grow(1.)
                .label(label)
                .selected(value == selected)
                .on_click(move |_, window, cx| {
                    change(&saved, window, cx, |prefs| set(prefs, value));
                })
        }))
        .into_any_element()
}
