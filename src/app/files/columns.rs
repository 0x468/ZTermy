use gpui_kit::{
    component::{
        ActiveTheme, Disableable, ElementExt, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::FluentBuilder,
    *,
};
use winsafe::{
    FILETIME, FileTimeToSystemTime, GetLocalTime, SYSTEMTIME, SystemTimeToTzSpecificLocalTime,
};

use super::{
    byte_size,
    sort::{Column, Key, Order},
};

const TIME: Pixels = px(124.);
const SIZE: Pixels = px(80.);

#[derive(Clone, Copy, Default)]
pub(super) struct Columns {
    pub order: Order,
    wide: bool,
}

fn local_time(ticks: u64) -> Option<SYSTEMTIME> {
    let utc = FileTimeToSystemTime(&FILETIME::from(ticks)).ok()?;
    SystemTimeToTzSpecificLocalTime(None, &utc).ok()
}

fn short_time(t: SYSTEMTIME, wide: bool) -> String {
    let (y, m, d, h, min) = (t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute);
    if wide {
        format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}")
    } else if y == GetLocalTime().wYear {
        format!("{m:02}-{d:02} {h:02}:{min:02}")
    } else {
        format!("{y:04}-{m:02}-{d:02}")
    }
}

pub(super) fn tooltip(
    name: SharedString,
    key: Key<'_>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + use<> {
    let (size, modified) = (key.size, key.modified);
    move |window, cx| {
        use std::fmt::Write;

        let mut text = name.to_string();
        if let Some(time) = modified.and_then(local_time) {
            let _ = write!(text, "\n{}:{:02}", short_time(time, true), time.wSecond);
        }
        if let Some(bytes) = size {
            let _ = write!(text, "\n{bytes} B");
        }
        crate::app::theme::text_tooltip(text.into())(window, cx)
    }
}

impl Columns {
    pub fn header<T: 'static>(
        self,
        side: &'static str,
        enabled: bool,
        columns: fn(&mut T) -> &mut Self,
        sort: fn(&mut T, Column, &mut Window, &mut Context<T>),
        cx: &mut Context<T>,
    ) -> Div {
        let owner = cx.entity();
        let active = cx.theme().primary;
        let muted = cx.theme().muted_foreground;
        let arrow = if self.order.descending {
            IconName::ChevronDown
        } else {
            IconName::ChevronUp
        };
        let mut header = div()
            .flex()
            .items_center()
            .flex_none()
            .h(px(26.))
            .pl_2()
            .pr_4()
            .on_prepaint(move |bounds, _, cx| {
                let wide = bounds.size.width >= px(456.);
                if wide != self.wide {
                    owner.update(cx, |files, cx| {
                        columns(files).wide = wide;
                        cx.notify();
                    });
                }
            });
        for (column, title) in [
            (Column::Name, "名称"),
            (Column::Modified, "修改时间"),
            (Column::Size, "大小"),
        ] {
            let current = column == self.order.column;
            let label = div()
                .flex()
                .items_center()
                .gap_1()
                .w_full()
                .text_xs()
                .text_color(if current { active } else { muted })
                .when(self.wide && column != Column::Name, |label| {
                    label.justify_end()
                })
                .child(title)
                .when(current, |label| {
                    label.child(Icon::new(arrow.clone()).xsmall())
                });
            let button = Button::new((side, column as usize))
                .ghost()
                .xsmall()
                .h(px(24.))
                .px_2()
                .accessibility_label(format!("{side}按{title}排序"))
                .when(current, |button| {
                    button.tooltip(if self.order.descending {
                        "当前降序"
                    } else {
                        "当前升序"
                    })
                })
                .disabled(!enabled)
                .child(label)
                .on_click(cx.listener(move |files, _, window, cx| sort(files, column, window, cx)));
            header = header.child(match (self.wide, column) {
                (true, Column::Name) => button.flex_1(),
                (true, Column::Modified) => button.w(TIME),
                (true, Column::Size) => button.w(SIZE + px(8.)),
                (false, Column::Modified) => button.w(px(86.)),
                (false, _) => button.w(px(62.)),
            });
        }
        header
    }

    pub fn details(self, row: Div, key: Key<'_>, cx: &App) -> Div {
        let cell = |value: Option<String>, width| {
            div()
                .flex_none()
                .w(width)
                .text_right()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .children(value)
        };
        row.when(self.wide || self.order.column == Column::Modified, |row| {
            let value = key
                .modified
                .and_then(local_time)
                .map(|t| short_time(t, self.wide));
            row.child(cell(value, if self.wide { TIME } else { SIZE }))
        })
        .when(self.wide || self.order.column != Column::Modified, |row| {
            row.child(cell(key.size.map(byte_size), SIZE))
        })
    }
}
