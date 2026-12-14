use std::ops::Range;

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        tag::Tag,
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::profiles::Login;

use super::{HostAction, catalog::Row, drag, menu, sidebar::HostSidebar};

pub(super) const ROW_HEIGHT: Pixels = px(42.);

fn compact(text: String) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_ellipsis_middle()
        .child(text)
}

fn address(entry: &Login) -> Div {
    let host = entry.host_label();
    let prefix = if entry.name.is_empty() {
        String::new()
    } else {
        format!("{}@", entry.endpoint.user)
    };
    // Keep the machine number in web-01.example.org visible even on a narrow dock.
    if let Some((node, domain)) = host.split_once('.')
        && entry.endpoint.host.parse::<std::net::IpAddr>().is_err()
    {
        div()
            .min_w_0()
            .flex()
            .child(compact(prefix + node).flex_shrink_0().max_w(relative(0.8)))
            .child(div().min_w_0().truncate().child(format!(".{domain}")))
    } else {
        compact(if prefix.is_empty() {
            host
        } else {
            prefix + &host
        })
    }
}

pub(super) fn login_button(
    index: usize,
    entry: &Login,
    title: String,
    highlighted: bool,
    pinned: bool,
    cx: &App,
) -> Button {
    let muted = cx.theme().muted_foreground;
    let (icon, method) = match (entry.key_path().is_some(), entry.protected.is_some()) {
        (true, true) => (IconName::KeyRound, "私钥已导入"),
        (true, false) => (IconName::KeyRound, "私钥文件"),
        (false, true) => (IconName::LockKeyhole, "密码已保存"),
        (false, false) => (IconName::LockKeyhole, "连接时输入密码"),
    };
    let (primary, secondary) = if entry.name.is_empty() {
        (address(entry), compact(entry.endpoint.user.clone()))
    } else {
        (compact(entry.name.clone()), address(entry))
    };
    let mut hint = format!("{title} · {method}");
    if !entry.group.is_empty() {
        hint.push_str(&format!("\n{}", entry.group));
    }
    if !entry.tags.is_empty() {
        hint.push_str(&format!("\n#{}", entry.tags.join("  #")));
    }
    let identity = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_start()
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_1p5()
                .child(primary.font_weight(FontWeight::SEMIBOLD))
                .when(pinned, |line| {
                    line.child(
                        Icon::new(IconName::Pin)
                            .xsmall()
                            .text_color(cx.theme().primary),
                    )
                })
                .when_some(entry.tags.split_first(), |line, (first, rest)| {
                    let label = match rest {
                        [] => format!("#{first}"),
                        [second] => format!("#{first}  #{second}"),
                        [second, others @ ..] => format!("#{first}  #{second} +{}", others.len()),
                    };
                    line.child(
                        Tag::secondary()
                            .small()
                            .flex_shrink_0()
                            .min_w_0()
                            .max_w(relative(0.42))
                            .child(div().truncate().text_color(cx.theme().primary).child(label)),
                    )
                }),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .when(entry.name.is_empty(), |line| line.gap_1())
                .text_xs()
                .text_color(muted)
                .child(secondary)
                .when(entry.endpoint.port != 22, |line| {
                    line.child(
                        div()
                            .flex_shrink_0()
                            .child(format!(":{}", entry.endpoint.port)),
                    )
                }),
        );
    Button::new(("open-saved", index))
        .ghost()
        .w_full()
        .h(ROW_HEIGHT - px(2.))
        .when(highlighted, |button| button.bg(cx.theme().list_active))
        .icon(Icon::new(icon).text_color(if highlighted { cx.theme().ring } else { muted }))
        .tooltip(hint)
        .accessibility_label(title)
        .child(identity)
}

fn login_row() -> Div {
    div()
        .h(ROW_HEIGHT)
        .w_full()
        .pl_1()
        .pr_4()
        .min_w_0()
        .flex()
        .items_center()
        .gap_1()
}

pub(super) fn directory_rows<V: HostSidebar>(
    owner: &V,
    range: Range<usize>,
    preview: bool,
    cx: &mut Context<V>,
) -> Vec<AnyElement> {
    let list = owner.list();
    let disabled = owner.disabled(cx);
    let muted = cx.theme().muted_foreground;
    let grouped = matches!(list.catalog.rows.first(), Some(Row::Group { .. }));
    range
        .map(|index| {
            let selected = list.selected == Some(index);
            // A background login can reorder the list between mouse down and mouse up.
            let item = &list.catalog.rows[index];
            let id = match item {
                Row::Group { .. } => ElementId::from(("saved-group", index)),
                Row::Host(i) => {
                    ElementId::from((SharedString::from(list.entries[*i].title()), index))
                }
            };
            let row = login_row()
                .id(id)
                .group("saved-row")
                .capture_key_down(cx.listener(move |owner, event, window, cx| {
                    owner.sidebar_key(Some(index), event, window, cx)
                }));
            let row = match item {
                Row::Group { name, count } => {
                    let collapsed = list.collapsed.contains(name);
                    let icon = if collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    };
                    let label = if name.is_empty() { "未分组" } else { name };
                    let text = format!("{} {label}", if collapsed { "展开" } else { "折叠" });
                    let name = name.clone();
                    let group = Button::new(("host-group", index))
                        .ghost()
                        .w_full()
                        .disabled(disabled)
                        .when(selected, |button| button.track_focus(&list.focus))
                        .accessibility_label(text.clone())
                        .tooltip(text)
                        .icon(Icon::new(icon).small().text_color(muted))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Icon::new(if collapsed {
                                        IconName::Folder
                                    } else {
                                        IconName::FolderOpen
                                    })
                                    .small()
                                    .text_color(cx.theme().primary),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(label.to_owned()),
                                )
                                .child(div().text_xs().text_color(muted).child(count.to_string())),
                        )
                        .on_click(cx.listener(move |owner, _, window, cx| {
                            owner.toggle_group(&name, window, cx)
                        }));
                    row.child(group)
                }
                Row::Host(i) => {
                    let i = *i;
                    let entry = &list.entries[i];
                    // A text filter always flattens groups. Enter uses its first match.
                    let active = if preview {
                        index == 0
                    } else {
                        owner
                            .active_login()
                            .is_some_and(|login| login.same_account(entry))
                    };
                    let title = entry.display_title();
                    let purpose = owner.purpose();
                    let alternate = purpose.alternate();
                    let protocol = alternate.protocol();
                    let entries = list.entries.clone();
                    let pinned = list.access.pinned.contains(&entry.endpoint);
                    let open = login_button(index, entry, title.clone(), active, pinned, cx)
                        .when(selected, |button| button.track_focus(&list.focus))
                        .disabled(disabled)
                        .on_click(cx.listener(move |owner, _, window, cx| {
                            owner.activate_host(
                                &entries[i],
                                HostAction::Connect(purpose),
                                window,
                                cx,
                            )
                        }));
                    let action = |id: &'static str,
                                  icon: IconName,
                                  label: String,
                                  tooltip: String,
                                  action: HostAction| {
                        let entries = list.entries.clone();
                        Button::new((id, index))
                            .ghost()
                            .small()
                            .flex_shrink_0()
                            .when(!V::DOCK && !selected && !active, |button| {
                                button
                                    .opacity(0.)
                                    .group_hover("saved-row", |style| style.opacity(1.))
                                    .focus(|style| style.opacity(1.))
                            })
                            .icon(Icon::new(icon).text_color(muted))
                            .accessibility_label(label)
                            .tooltip(tooltip)
                            .disabled(disabled)
                            .on_click(cx.listener(move |owner, _, window, cx| {
                                owner.activate_host(&entries[i], action, window, cx)
                            }))
                    };
                    let host = div()
                        .id(("move-host", index))
                        .flex_1()
                        .min_w_0()
                        .child(open)
                        .when(grouped && !disabled, |host| drag::attach(host, i, list, cx));
                    row.when(grouped, |row| row.pl_5())
                        .child(host)
                        .child(action(
                            "host-alternate",
                            alternate.host_icon(),
                            format!("{protocol} · {title}"),
                            format!("打开 {protocol} · Alt+Enter"),
                            HostAction::Connect(alternate),
                        ))
                        .when(!V::DOCK, |row| {
                            row.child(action(
                                "host-edit",
                                IconName::Pencil,
                                format!("编辑 {title}"),
                                "编辑连接 · F2".into(),
                                HostAction::Edit,
                            ))
                        })
                }
            };
            if disabled {
                row.into_any_element()
            } else {
                menu::with_menu(row, owner, index, cx)
            }
        })
        .collect()
}
