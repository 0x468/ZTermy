mod navigation;

use gpui_kit::{
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        ActiveTheme, ElementExt, Icon, Sizable,
        input::{InputEvent, InputState},
        scroll::ScrollableElement,
    },
    prelude::FluentBuilder,
    *,
};

use super::{Preferences, SavedConnections, controls::Item, family, font, preferences, preview};

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    General,
    Terminal,
    Files,
    Modified,
}

struct Section {
    scope: Scope,
    title: &'static str,
    keywords: &'static str,
    icon: IconName,
    items: &'static [Item],
}

const SECTIONS: [Section; 6] = [
    Section {
        scope: Scope::General,
        title: "常规",
        keywords: "常规 general",
        icon: IconName::SlidersHorizontal,
        items: &[
            Item::Appearance,
            Item::Startup,
            Item::Motion,
            Item::LastTab,
            Item::Tray,
            Item::Topmost,
        ],
    },
    Section {
        scope: Scope::Terminal,
        title: "终端外观",
        keywords: "终端 外观 terminal appearance shell ssh",
        icon: IconName::SquareTerminal,
        items: &[Item::Family, Item::Font, Item::Theme],
    },
    Section {
        scope: Scope::Terminal,
        title: "鼠标与复制",
        keywords: "终端 鼠标 复制 terminal shell ssh mouse clipboard",
        icon: IconName::Mouse,
        items: &[Item::RightClick, Item::Copy, Item::Clear],
    },
    Section {
        scope: Scope::Terminal,
        title: "会话",
        keywords: "终端 会话 terminal shell ssh session",
        icon: IconName::Monitor,
        items: &[Item::Exit, Item::Keep],
    },
    Section {
        scope: Scope::Files,
        title: "文件操作",
        keywords: "文件管理 文件操作 ssh sftp file",
        icon: IconName::Folder,
        items: &[
            Item::Open,
            Item::Editor,
            Item::CustomEditor,
            Item::FollowDirectory,
        ],
    },
    Section {
        scope: Scope::Files,
        title: "同名文件",
        keywords: "文件管理 同名文件 传输 冲突 已存在 询问 不再询问 覆盖 替换 跳过 ssh sftp file transfer conflict existing ask overwrite replace skip",
        icon: IconName::ArrowUpDown,
        items: &[Item::UploadConflict, Item::DownloadConflict],
    },
];

pub(super) fn compact(window: &Window) -> bool {
    let viewport = window.viewport_size();
    viewport.width < px(760.) || viewport.height < px(540.)
}

pub(super) fn header_inset(compact: bool) -> Pixels {
    px(if compact { 12. } else { 16. })
}

pub(super) struct Panel {
    saved: Entity<SavedConnections>,
    field: Entity<InputState>,
    scope: Scope,
    family: family::Picker,
    font: font::Control,
    focus: FocusHandle,
    groups: [FocusHandle; SECTIONS.len()],
    last_focus: Option<WeakFocusHandle>,
    scroll: ScrollHandle,
    _events: Vec<Subscription>,
}

impl Panel {
    pub(super) fn new(
        saved: Entity<SavedConnections>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("搜索设置"));
        let input = cx.subscribe(&field, |panel, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                if panel.scope != Scope::Modified && panel.field.read(cx).value().is_empty() {
                    panel.scroll_to(panel.scope);
                } else {
                    panel.scroll.set_offset(Point::default());
                }
                cx.notify();
            }
        });
        // Kit restores focus to the nearest mounted ancestor when a filtered row disappears.
        let focus = cx.focus_handle();
        let groups = std::array::from_fn(|_| cx.focus_handle());
        let mut events = vec![input];
        for handle in std::iter::once(&focus).chain(&groups) {
            events.push(cx.on_focus(handle, window, |panel, window, cx| {
                window.focus(&panel.field.focus_handle(cx), cx);
            }));
        }
        Self {
            scope: Scope::General,
            family: family::Picker::new(&saved, window, cx),
            font: font::Control::new(&saved, window, cx),
            saved,
            field,
            focus,
            groups,
            last_focus: None,
            scroll: ScrollHandle::new(),
            _events: events,
        }
    }

    fn visible_scope(&self) -> Scope {
        let scroll = &self.scroll;
        let top = -scroll.offset().y;
        let max = scroll.max_offset().y;
        // The last group can be shorter than the viewport.
        if max > px(0.) && top >= max - px(1.) {
            return Scope::Files;
        }
        let edge = scroll.bounds().top() + top + px(1.);
        let first = (0..SECTIONS.len())
            .rfind(|&i| scroll.bounds_for_item(i).is_some_and(|b| b.top() <= edge))
            .unwrap_or(0);
        SECTIONS[first].scope
    }

    fn scroll_to(&self, scope: Scope) {
        let index = SECTIONS.iter().position(|s| s.scope == scope).unwrap();
        self.scroll.scroll_to_top_of_item(index);
    }

    fn rows(
        &self,
        section: &Section,
        query: &str,
        prefs: &Preferences,
    ) -> impl Iterator<Item = Item> {
        let visible = move |item: Item| {
            (self.scope != Scope::Modified || item.modified(prefs))
                && item.matches(section.keywords, query)
        };
        section.items.iter().copied().filter(move |&item| {
            // Show the enabling choice next to a disabled retention switch, even during search.
            visible(item) || (item == Item::Exit && prefs.close_on_exit && visible(Item::Keep))
        })
    }

    fn results(&self, query: &str, prefs: &Preferences) -> impl Iterator<Item = Item> {
        SECTIONS
            .iter()
            .flat_map(move |section| self.rows(section, query, prefs))
    }

    fn search(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.key == "f"
            && key.modifiers == Modifiers::control()
            && !self.field.read(cx).is_composing()
        {
            self.field.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
            window.prevent_default();
            cx.stop_propagation();
        }
    }

    fn clear_search(
        &mut self,
        _: &base::actions::Cancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.field.read(cx);
        if field.value().is_empty() {
            cx.propagate();
        } else if !field.is_composing() {
            self.field.update(cx, |input, cx| {
                input.clean(window, cx);
                input.focus(window, cx);
            });
        }
    }

    fn focus_result(
        &mut self,
        _: &base::actions::Confirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.field.read(cx);
        let query = field.value().to_lowercase();
        if !field.is_composing() && self.results(&query, preferences(cx)).next().is_some() {
            self.scroll.set_offset(Point::default());
            window.focus_next(cx);
        }
    }

    fn content(
        &mut self,
        query: &str,
        compact: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        // Reveal a new keyboard target once. Subsequent wheel scrolling stays under user control.
        let focused = window.focused(cx).map(|handle| handle.downgrade());
        let reveal = focused != self.last_focus && window.last_input_was_keyboard();
        self.last_focus = focused;
        let prefs = preferences(cx);
        let theme = cx.theme();
        let owner = cx.weak_entity();
        let mut body = div()
            .id("settings-results")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .when_else(
                compact,
                |body| body.px_3().pb_3(),
                |body| body.px_5().pb_5(),
            );
        let mut visible = 0;
        for (section, group) in SECTIONS.iter().zip(&self.groups) {
            let mut rows = self.rows(section, query, prefs).peekable();
            if rows.peek().is_none() {
                continue;
            }
            if reveal && group.contains_focused(window, cx) {
                self.scroll.scroll_to_item(visible);
            }
            visible += 1;
            let title = div()
                .flex()
                .items_center()
                .gap_2()
                .h(px(if compact { 32. } else { 36. }))
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(Icon::new(section.icon).small().text_color(theme.primary))
                .child(section.title);
            let mut card = div()
                .bg(theme.popover)
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .px(if compact { px(10.) } else { px(14.) });
            if section.items.contains(&Item::Family) {
                card = card.child(div().pt_2().child(preview::sample(compact, cx)));
            }
            for (index, item) in rows.enumerate() {
                if index > 0 {
                    card = card.child(div().h_px().bg(theme.border.opacity(0.65)));
                }
                card =
                    card.child(item.row(prefs, &self.family, &self.font, &self.saved, compact, cx));
            }
            body = body.child(
                div()
                    .track_focus(group)
                    .flex_none()
                    .child(title)
                    .child(card),
            );
        }
        if visible == 0 {
            let modified = self.scope == Scope::Modified && query.trim().is_empty();
            body = body.child(
                div()
                    .id("empty-settings")
                    .test_support()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .pt_12()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(
                        Icon::new(if modified {
                            IconName::CircleCheck
                        } else {
                            IconName::SearchX
                        })
                        .large(),
                    )
                    .child(if modified {
                        "暂无修改"
                    } else {
                        "未找到匹配的设置"
                    }),
            );
        }
        div()
            .relative()
            .min_h_0()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(body)
            .when(self.scope != Scope::Modified && query.is_empty(), |el| {
                // Wheel and scroll-to-item offsets are applied during layout.
                el.on_prepaint(move |_, window, cx| {
                    let Some(view) = owner.upgrade() else { return };
                    let panel = view.read(cx);
                    let scope = panel.visible_scope();
                    if panel.scope != scope {
                        window.defer(cx, move |_, cx| {
                            view.update(cx, |panel, cx| {
                                panel.scope = scope;
                                cx.notify();
                            });
                        });
                    }
                })
            })
            .vertical_scrollbar(&self.scroll)
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let compact = compact(window);
        let height = (viewport.height - px(if compact { 36. } else { 44. })).min(px(748.))
            - header_inset(compact);
        let query = self.field.read(cx).value().to_lowercase();
        let nav = self.navigation(compact, window, cx);
        let header = self.header(&query, compact, cx);
        div()
            .id("settings-panel")
            .test_support()
            .track_focus(&self.focus)
            .w_full()
            .h(height)
            .flex_none()
            .flex()
            .flex_col()
            .capture_key_down(cx.listener(Self::search))
            .on_action(cx.listener(Self::clear_search))
            .child(header)
            .child(
                div()
                    .key_context("DialogControls")
                    .rounded_b(cx.theme().radius_lg)
                    .overflow_hidden()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(compact, |el| el.flex_col())
                    .child(nav)
                    .child(self.content(&query, compact, window, cx)),
            )
    }
}
