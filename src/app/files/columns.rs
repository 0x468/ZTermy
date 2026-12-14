use gpui_kit::{
    component::{
        ActiveTheme, Disableable, ElementExt, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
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
const SHORT_TIME: Pixels = px(96.);
const SIZE: Pixels = px(80.);

#[derive(Clone, Copy, Default, PartialEq)]
enum Width {
    NameOnly,
    #[default]
    Compact,
    Full,
}

impl Width {
    fn for_panel(width: Pixels) -> Self {
        if width >= px(456.) {
            Self::Full
        } else if width >= px(280.) {
            Self::Compact
        } else {
            Self::NameOnly
        }
    }
}

impl Column {
    fn title(self) -> &'static str {
        match self {
            Self::Name => "名称",
            Self::Modified => "修改时间",
            Self::Size => "大小",
        }
    }
}

impl Order {
    fn arrow(self) -> IconName {
        if self.descending {
            IconName::ChevronDown
        } else {
            IconName::ChevronUp
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Columns {
    pub order: Order,
    width: Width,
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
    pub(super) fn compact(self) -> bool {
        self.width != Width::Full
    }

    // Keep the heading and all virtual rows on the same pair of column widths.
    fn metadata(self) -> (Option<Pixels>, Option<Pixels>) {
        match self.width {
            Width::NameOnly => (None, None),
            Width::Compact if self.order.column == Column::Modified => (Some(SHORT_TIME), None),
            Width::Compact => (None, Some(SIZE)),
            Width::Full => (Some(TIME), Some(SIZE)),
        }
    }

    fn sort_menu<T: 'static>(
        self,
        side: &'static str,
        enabled: bool,
        sort: fn(&mut T, Column, &mut Window, &mut Context<T>),
        cx: &Context<T>,
    ) -> impl IntoElement + use<T> {
        let owner = cx.weak_entity();
        let label = SharedString::from(format!("{side}排序方式"));
        let order = self.order;
        let hidden = self.width == Width::NameOnly && order.column != Column::Name;
        let direction = if order.descending { "降序" } else { "升序" };
        Button::new(label.clone())
            .ghost()
            .xsmall()
            .icon(gpui_kit::assets::IconName::ArrowUpDown)
            .when(hidden, |button| {
                button
                    .toggled(true)
                    .label(order.column.title())
                    .icon(order.arrow())
            })
            .accessibility_label(label.clone())
            .tooltip(format!("按{}排序 · {direction}", order.column.title()))
            .disabled(!enabled)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let mut menu = menu.min_w(px(128.)).accessibility_label(label.clone());
                for column in [Column::Name, Column::Modified, Column::Size] {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(column.title())
                            .checked(column == order.column)
                            .on_click(move |_, window, cx| {
                                let owner = owner.clone();
                                window.defer(cx, move |window, cx| {
                                    let _ = owner
                                        .update(cx, |files, cx| sort(files, column, window, cx));
                                });
                            }),
                    );
                }
                menu
            })
    }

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
        let (time, size) = self.metadata();
        let header = div()
            .flex()
            .gap_2()
            .items_center()
            .flex_none()
            .h(px(26.))
            .pl_2()
            .pr_4()
            .on_prepaint(move |bounds, window, cx| {
                let width = Width::for_panel(bounds.size.width);
                if width != self.width {
                    owner.update(cx, |files, _| columns(files).width = width);
                    window.on_next_frame(move |_, cx| {
                        owner.update(cx, |_, cx| cx.notify());
                    });
                }
            });
        let button = |column: Column| {
            let title = column.title();
            let current = column == self.order.column;
            let label = div()
                .flex()
                .items_center()
                .gap_1()
                .w_full()
                .text_xs()
                .text_color(if current { active } else { muted })
                .when(column != Column::Name, |label| label.justify_end())
                .when(current && column != Column::Name, |label| {
                    label.child(Icon::new(self.order.arrow()).xsmall())
                })
                .child(title)
                .when(current && column == Column::Name, |label| {
                    label.child(Icon::new(self.order.arrow()).xsmall())
                });
            Button::new((side, column as usize))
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
                .on_click(cx.listener(move |files, _, window, cx| sort(files, column, window, cx)))
        };
        header
            .child(button(Column::Name).flex_1().min_w_0())
            .when(self.compact(), |row| {
                row.child(self.sort_menu(side, enabled, sort, cx))
            })
            .when_some(time, |row, width| {
                row.child(button(Column::Modified).w(width).flex_none())
            })
            .when_some(size, |row, width| {
                row.child(button(Column::Size).w(width).flex_none())
            })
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
        let (time, size) = self.metadata();
        row.when_some(time, |row, width| {
            let value = key
                .modified
                .and_then(local_time)
                .map(|t| short_time(t, self.width == Width::Full));
            row.child(cell(value, width))
        })
        .when_some(size, |row, width| {
            row.child(cell(key.size.map(byte_size), width))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Button, Column, Columns, Key};
    use gpui_kit::{
        AppContext, Context, IntoElement, ParentElement, Render, Styled, TestAppContext,
        VisualTestContext, Window, base::Root, div, px, size, test::TestWindowExt,
    };

    impl Render for Columns {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let key = Key {
                name: b"file",
                directory: false,
                size: Some(123),
                modified: Some(0),
            };
            let row = div()
                .flex()
                .gap_2()
                .pl_2()
                .pr_4()
                .child(Button::new("file").label("report.txt").flex_1());
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.header(
                    "远端",
                    true,
                    |columns| columns,
                    |columns, column, _, cx| {
                        columns.order.column = column;
                        cx.notify();
                    },
                    cx,
                ))
                .child(self.details(row, key, cx))
        }
    }

    #[gpui_kit::test]
    fn resizing_preserves_the_chosen_sort_and_only_labels_visible_details(cx: &mut TestAppContext) {
        cx.update(crate::app::theme::init);
        let (_, ui) = cx.add_window_view(|window, cx| {
            let columns = cx.new(|_| Columns::default());
            Root::new(columns, window, cx)
        });
        let check = |ui: &mut VisualTestContext, width, time, size_visible| {
            ui.simulate_resize(size(px(width), px(240.)));
            ui.run_until_parked();
            ui.update(|window, cx| {
                window.render_frame(cx);
                let modified = window.try_find(("远端", Column::Modified as usize));
                let size = window.try_find(("远端", Column::Size as usize));
                assert_eq!(modified.is_some(), time);
                assert_eq!(size.is_some(), size_visible);
                let right = window.find("file").bounds().right();
                if let Some(first) = modified.or(size) {
                    assert_eq!(right + window.rem_size() * 0.5, first.bounds().left());
                }
            });
        };
        check(ui, 310., false, true);
        ui.update(|window, cx| {
            window.click("远端排序方式", cx);
            window.render_frame(cx);
            window.press("down", cx);
            window.press("down", cx);
            window.press("enter", cx);
        });
        check(ui, 310., true, false);
        check(ui, 260., false, false);
        check(ui, 500., true, true);
        check(ui, 310., true, false);
    }
}
