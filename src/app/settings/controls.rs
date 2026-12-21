mod segments;
#[cfg(test)]
mod tests;

use gpui_kit::{
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        kbd::Kbd,
        switch::Switch,
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    APPEARANCES, ConflictPolicy, Motion, Preferences, RightClick, SavedConnections, Startup,
    change, editor, family, font,
};
use crate::app::files::{Program, available_editors};
use segments::choices;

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
    // Append new settings to preserve reset button IDs. The panel owns the display order.
    Motion,
    UploadConflict,
    DownloadConflict,
    CustomEditor,
    FollowDirectory,
    LastTab,
    Tray,
    Topmost,
}

impl Item {
    fn title(self) -> &'static str {
        match self {
            Self::LastTab => "关闭最后一个标签页",
            Self::Tray => "关闭窗口时收至托盘",
            Self::Topmost => "窗口置顶",
            Self::Appearance => "程序主题",
            Self::Startup => "恢复工作区",
            Self::Motion => "界面动画",
            Self::Family => "终端字体",
            Self::Font => "默认字号",
            Self::Theme => "终端配色",
            Self::RightClick => "右键行为",
            Self::Clear => "手动复制后清除选区",
            Self::Copy => "选中即复制",
            Self::Exit => "会话结束后",
            Self::Keep => "保留终端内容",
            Self::Open => "打开方式",
            Self::FollowDirectory => "新文件栏跟随终端目录",
            Self::Editor => "默认编辑器",
            Self::CustomEditor => "自定义编辑器",
            Self::UploadConflict => "上传时",
            Self::DownloadConflict => "下载时",
        }
    }

    pub(super) fn matches(self, section: &str, query: &str) -> bool {
        let aliases = match self {
            Self::Appearance => "外观 深色 浅色 跟随系统 theme appearance dark light system",
            Self::LastTab => "末尾 首页 退出 last tab close home",
            Self::Tray => "后台 托盘 最小化 background tray",
            Self::Topmost => "始终 最前 always on top pin",
            Self::Startup => {
                "启动 历史 会话 重启 询问 自动恢复 startup restore session history workspace"
            }
            Self::Motion => {
                "动画 动效 减少动态效果 系统默认 始终开启 始终关闭 motion animation transition accessibility"
            }
            Self::Family => "等宽 字形 font family monospace typeface",
            Self::Font => "字体大小 缩放 font size zoom",
            Self::RightClick => "鼠标 右击 菜单 复制 粘贴 mouse right click menu copy paste",
            Self::Clear => "右键 选择 取消选中 保留选区 clear copy selection",
            Self::Theme => "主题 外观 跟随程序 始终深色 theme color dark",
            Self::Copy => "剪贴板 选择 选中复制 自动复制 鼠标 copy on select clipboard mouse",
            Self::Exit => "终端 退出 断开 关闭窗格 保留窗格 session exit close disconnect",
            Self::Keep => {
                "会话 退出 断开 重连 输出 历史 缓冲区 keep output history exit scrollback reconnect"
            }
            Self::Open => "单击 双击 鼠标 目录 点击 click single double open mouse",
            Self::FollowDirectory => "同步 路径 文件夹 工作目录 follow cwd directory osc 7 tmux",
            Self::Editor => {
                "编辑 外部 外置 自定义 内置 记事本 f4 vs code vscode notepad editor custom"
            }
            Self::CustomEditor => "外部 外置 本机 选择程序 路径 f4 exe custom external editor path",
            Self::UploadConflict => "上传同名 远端 upload remote",
            Self::DownloadConflict => "下载同名 本机 download local",
        };
        query.split_whitespace().all(|word| {
            self.title().contains(word) || section.contains(word) || aliases.contains(word)
        })
    }

    fn reset(self, prefs: &mut Preferences) {
        let defaults = Preferences::default();
        match self {
            Self::LastTab => prefs.close_last_tab = defaults.close_last_tab,
            Self::Tray => prefs.close_to_tray = defaults.close_to_tray,
            Self::Topmost => prefs.always_on_top = defaults.always_on_top,
            Self::Appearance => prefs.appearance = defaults.appearance,
            Self::Startup => prefs.startup = defaults.startup,
            Self::Motion => prefs.motion = defaults.motion,
            Self::Family => prefs.font_family = defaults.font_family,
            Self::Font => prefs.font_size = defaults.font_size,
            Self::RightClick => prefs.right_click = defaults.right_click,
            Self::Clear => prefs.clear_after_copy = defaults.clear_after_copy,
            Self::Theme => prefs.follow_theme = defaults.follow_theme,
            Self::Copy => prefs.copy_on_select = defaults.copy_on_select,
            Self::Exit => prefs.close_on_exit = defaults.close_on_exit,
            Self::Keep => prefs.keep_output = defaults.keep_output,
            Self::Open => prefs.single_click = defaults.single_click,
            Self::FollowDirectory => prefs.follow_directory = defaults.follow_directory,
            Self::Editor => prefs.editor = defaults.editor,
            Self::CustomEditor => {
                prefs.custom_editor = None;
                if prefs.editor == Some(Program::Custom) {
                    prefs.editor = defaults.editor;
                }
            }
            Self::UploadConflict => prefs.upload_conflict = defaults.upload_conflict,
            Self::DownloadConflict => prefs.download_conflict = defaults.download_conflict,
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
        compact: bool,
        cx: &App,
    ) -> Div {
        let width = px(if compact { 238. } else { 286. });
        let disabled = self == Self::Keep && prefs.close_on_exit;
        let toggle = |id: &'static str, checked, set: fn(&mut Preferences, bool)| {
            let saved = saved.clone();
            Switch::new(id)
                .accessibility_label(self.title())
                .checked(checked)
                .disabled(disabled)
                .on_change(move |checked, window, cx| {
                    change(&saved, window, cx, |prefs| set(prefs, *checked));
                })
                .into_any_element()
        };
        let control = match self {
            Self::LastTab => choices(
                "last-tab",
                width,
                saved,
                [("返回首页", false), ("关闭窗口", true)],
                prefs.close_last_tab,
                |prefs, value| prefs.close_last_tab = value,
            ),
            Self::Tray => toggle("tray", prefs.close_to_tray, |p, v| p.close_to_tray = v),
            Self::Topmost => toggle("always-on-top", prefs.always_on_top, |p, v| {
                p.always_on_top = v
            }),
            Self::Appearance => choices(
                "appearance",
                width,
                saved,
                APPEARANCES,
                prefs.appearance,
                |prefs, value| prefs.appearance = value,
            ),
            Self::Startup => choices(
                "startup",
                width,
                saved,
                [
                    ("不恢复", Startup::Off),
                    ("询问", Startup::Ask),
                    ("自动恢复", Startup::Restore),
                ],
                prefs.startup,
                |prefs, value| prefs.startup = value,
            ),
            Self::Motion => choices(
                "motion",
                width,
                saved,
                [
                    ("系统默认", Motion::System),
                    ("始终开启", Motion::On),
                    ("始终关闭", Motion::Off),
                ],
                prefs.motion,
                |prefs, value| prefs.motion = value,
            ),
            Self::Family => div().w(width).child(family.view()).into_any_element(),
            Self::Font => div()
                .id("font-size")
                .test_support()
                .w(px(144.))
                .child(font.view())
                .into_any_element(),
            Self::Theme => choices(
                "terminal-theme",
                width,
                saved,
                [("跟随程序", true), ("始终深色", false)],
                prefs.follow_theme,
                |prefs, value| prefs.follow_theme = value,
            ),
            Self::RightClick => choices(
                "right-click",
                width,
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
                width,
                saved,
                [("保留窗格", false), ("关闭窗格", true)],
                prefs.close_on_exit,
                |prefs, value| prefs.close_on_exit = value,
            ),
            Self::FollowDirectory => toggle("follow-directory", prefs.follow_directory, |p, v| {
                p.follow_directory = v
            }),
            Self::Open => choices(
                "file-open",
                width,
                saved,
                [("双击", false), ("单击", true)],
                prefs.single_click,
                |prefs, value| prefs.single_click = value,
            ),
            Self::UploadConflict | Self::DownloadConflict => {
                let upload = self == Self::UploadConflict;
                let (id, selected) = if upload {
                    ("upload-conflict", prefs.upload_conflict)
                } else {
                    ("download-conflict", prefs.download_conflict)
                };
                let options = [
                    ("询问", ConflictPolicy::Ask),
                    ("覆盖", ConflictPolicy::Overwrite),
                    ("跳过", ConflictPolicy::Skip),
                ]
                .map(|(label, policy)| {
                    let name: SharedString = format!("{}{label}", self.title()).into();
                    let button = Button::new(name.clone())
                        .label(label)
                        .accessibility_label(name);
                    (button, policy)
                });
                segments::button_choices(
                    id,
                    width,
                    saved,
                    options,
                    selected,
                    move |prefs, value| prefs.set_conflict(upload, value),
                )
            }
            Self::Editor => {
                let programs = available_editors(cx);
                let selected = prefs
                    .editor
                    .filter(|p| programs.clone().any(|item| item == *p));
                choices(
                    "editor",
                    width,
                    saved,
                    std::iter::once(("内置", None))
                        .chain(programs.map(|program| (program.label(), Some(program)))),
                    selected,
                    |prefs, value| prefs.editor = value,
                )
            }
            Self::CustomEditor => editor::picker(width, prefs.custom_editor.as_deref(), saved),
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
            .flex_none()
            .items_center()
            .h(px(if compact { 36. } else { 40. }))
            .gap(if compact { px(4.) } else { px(8.) })
            .text_sm()
            .child(
                div()
                    .whitespace_nowrap()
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
                    Self::CustomEditor => "清除自定义编辑器".to_owned(),
                    Self::UploadConflict => "重置上传同名处理".to_owned(),
                    Self::DownloadConflict => "重置下载同名处理".to_owned(),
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
