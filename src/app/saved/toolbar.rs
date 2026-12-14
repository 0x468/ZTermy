use super::{
    SavedList,
    catalog::{Row, Scope},
    sidebar::{HostSidebar, Placement},
};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        kbd::Kbd,
        label::Label,
        live_region::LiveRegion,
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};
use ztermy::ssh::profiles::Login;

pub(super) fn toolbar<V: HostSidebar>(
    owner: &V,
    placement: Placement,
    query: &str,
    preview: Option<&Login>,
    window: &Window,
    cx: &mut Context<V>,
) -> Div {
    let list = owner.list();
    let muted = cx.theme().muted_foreground;
    let wide = placement == Placement::Home;
    let disabled = owner.disabled(cx);
    let filtered = !query.is_empty();
    let total = list.catalog.total;
    let title = match list.scope {
        Scope::All => "主机",
        Scope::Pinned => "置顶主机",
        Scope::Recent => "最近使用",
    };
    let count = if filtered {
        format!("{} / {total}", list.catalog.matches)
    } else {
        total.to_string()
    };
    let count = || {
        LiveRegion::new("host-count", count.clone())
            .text_xs()
            .flex_shrink_0()
            .text_color(muted)
    };
    let mut tools = div().flex().items_center().gap_1().flex_shrink_0();
    if let Some(Row::Group { .. }) = list.catalog.rows.first() {
        let collapse = list
            .catalog
            .rows
            .iter()
            .any(|row| matches!(row, Row::Host(_)));
        let label = if collapse {
            "全部折叠"
        } else {
            "全部展开"
        };
        tools = tools.child(
            Button::new("toggle-all-groups")
                .ghost()
                .small()
                .icon(if collapse {
                    IconName::ChevronsDownUp
                } else {
                    IconName::ChevronsUpDown
                })
                .accessibility_label(label)
                .tooltip(label)
                .disabled(disabled)
                .on_click(cx.listener(move |owner, _, _, cx| {
                    owner.directory_active();
                    owner.list_mut().toggle_all(collapse, cx);
                    cx.notify();
                })),
        );
    }
    if !list.entries.tags().is_empty() {
        tools = tools.child(tag_filter(list, disabled, query));
    }
    tools = tools.child(scope_filter(list, disabled, cx));
    let shortcut = if let Some(login) = preview {
        let protocol = owner.purpose().protocol();
        Some(
            div()
                .id("enter-host")
                .role(Role::Label)
                .aria_value(format!("Enter · {protocol} · {}", login.display_title()))
                .child(Kbd::label(format!("{protocol} ↵")).outline())
                .into_any_element(),
        )
    } else if wide && !filtered {
        Kbd::binding_for_action(
            &crate::app::FilterConnections,
            Some("ConnectionLanding"),
            window,
        )
        .map(|key| key.outline().into_any_element())
    } else {
        None
    };
    let search = div()
        .min_w_0()
        .flex_1()
        .capture_key_down(
            cx.listener(|owner, event, window, cx| owner.sidebar_key(None, event, window, cx)),
        )
        .child(
            Input::new(&list.field)
                .aria_label(if V::DOCK {
                    "筛选主机"
                } else {
                    "筛选已保存的连接"
                })
                .prefix(Icon::new(IconName::Search).small())
                .when(V::DOCK, |input| input.small())
                .when_some(shortcut, |input, key| input.suffix(key))
                .cleanable(true)
                .disabled(disabled),
        );
    let mut header = div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap_2()
        .when(wide, |header| header.px_3())
        .when(V::DOCK, |header| header.px_2().pt_1());
    let mut line = div().flex().items_center().gap_1().child(search);
    if wide {
        header = header.child(
            div()
                .flex()
                .h(px(24.))
                .items_center()
                .gap_2()
                .child(Icon::new(IconName::Server).small().text_color(muted))
                .child(
                    Label::new(title)
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(count())
                .child(div().flex_1())
                .child(tools),
        );
    } else {
        line = line
            .when(filtered && !V::DOCK, |line| line.child(count()))
            .child(tools);
    }
    header.child(line)
}

fn scope_filter<V: HostSidebar>(
    list: &SavedList,
    disabled: bool,
    cx: &Context<V>,
) -> impl IntoElement + use<V> {
    let owner = cx.weak_entity();
    let current = list.scope;
    let has_recent = !list.access.recent.is_empty();
    Button::new("host-scope")
        .ghost()
        .small()
        .icon(match current {
            Scope::All => IconName::ListFilter,
            Scope::Pinned => IconName::Pin,
            Scope::Recent => IconName::RotateCcwClock,
        })
        .toggled(current != Scope::All)
        .accessibility_label("主机范围")
        .tooltip("主机范围")
        .disabled(disabled)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let mut menu = menu.min_w(px(148.)).accessibility_label("主机范围");
            for (scope, label) in [
                (Scope::All, "全部主机"),
                (Scope::Pinned, "置顶主机"),
                (Scope::Recent, "最近使用"),
            ] {
                let owner = owner.clone();
                menu = menu.item(
                    PopupMenuItem::new(label)
                        .checked(scope == current)
                        .on_click(move |_, window, cx| {
                            let owner = owner.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = owner.update(cx, |owner, cx| {
                                    owner.switch_scope(scope, window, cx);
                                });
                            });
                        }),
                );
            }
            menu.when(has_recent, |menu| {
                let owner = owner.clone();
                menu.separator()
                    .item(
                        PopupMenuItem::new("清空最近使用").on_click(move |_, window, cx| {
                            let owner = owner.clone();
                            window.defer(cx, move |window, cx| {
                                let _ =
                                    owner.update(cx, |owner, cx| owner.clear_recent(window, cx));
                            });
                        }),
                    )
            })
        })
}

fn tag_filter(list: &SavedList, disabled: bool, query: &str) -> impl IntoElement + use<> {
    let field = list.field.clone();
    let entries = list.entries.clone();
    let active = query.split_whitespace().any(|w| w.starts_with('#'));
    Button::new("host-tags")
        .ghost()
        .small()
        .icon(IconName::Tags)
        .toggled(active)
        .accessibility_label("筛选标签")
        .tooltip("筛选标签")
        .disabled(disabled)
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
            let query = field.read(cx).value();
            let mut menu = menu
                .min_w(px(148.))
                .scrollable(true)
                .accessibility_label("标签");
            for (key, tag) in entries.tags() {
                let field = field.clone();
                let token = format!("#{tag}");
                let normalized = format!("#{key}");
                let selected = query
                    .split_whitespace()
                    .any(|word| word.to_lowercase() == normalized);
                menu = menu.item(
                    PopupMenuItem::new(token.clone())
                        .checked(selected)
                        .on_click(move |_, window, cx| {
                            field.update(cx, |field, cx| {
                                let current = field.value();
                                let mut words: Vec<_> = current
                                    .split_whitespace()
                                    .filter(|word| {
                                        *word != "#" && word.to_lowercase() != normalized
                                    })
                                    .collect();
                                if !selected {
                                    words.push(&token);
                                }
                                field.replace_all(words.join(" "), window, cx);
                                field.focus(window, cx);
                            });
                        }),
                );
            }
            menu
        })
}
