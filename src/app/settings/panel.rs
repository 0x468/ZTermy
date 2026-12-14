use gpui_kit::{
    assets::IconName,
    base::TestSupportExt as _,
    component::{
        ActiveTheme, Icon, Selectable, Sizable,
        button::{Button, ButtonGroup},
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement,
    },
    *,
};

use super::{Preferences, SavedConnections, controls::Item, family, font, preferences};

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    All,
    General,
    Terminal,
    Files,
    Modified,
}

impl Scope {
    fn title(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::General => "常规",
            Self::Terminal => "终端",
            Self::Files => "文件",
            Self::Modified => "已修改",
        }
    }
}

struct Section {
    scope: Scope,
    keywords: &'static str,
    icon: IconName,
    items: &'static [Item],
}

const SECTIONS: [Section; 3] = [
    Section {
        scope: Scope::General,
        keywords: "常规 general",
        icon: IconName::Settings,
        items: &[Item::Appearance, Item::Startup],
    },
    Section {
        scope: Scope::Terminal,
        keywords: "终端 terminal shell ssh",
        icon: IconName::SquareTerminal,
        items: &[
            Item::Family,
            Item::Font,
            Item::Theme,
            Item::RightClick,
            Item::Copy,
            Item::Clear,
            Item::Exit,
            Item::Keep,
        ],
    },
    Section {
        scope: Scope::Files,
        keywords: "文件 ssh sftp file",
        icon: IconName::Folder,
        items: &[Item::Open, Item::Editor],
    },
];

pub(super) fn height(window: &Window) -> Pixels {
    (window.viewport_size().height - px(32.)).min(px(558.))
}

pub(super) struct Panel {
    saved: Entity<SavedConnections>,
    field: Entity<InputState>,
    scope: Scope,
    family: family::Picker,
    font: font::Control,
    focus: FocusHandle,
    _events: [Subscription; 2],
}

impl Panel {
    pub(super) fn new(
        saved: Entity<SavedConnections>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("搜索设置"));
        let input = cx.subscribe(&field, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        // Kit restores focus to the nearest mounted ancestor when a filtered row disappears.
        let focus = cx.focus_handle();
        let restore = cx.on_focus(&focus, window, |panel, window, cx| {
            window.focus(&panel.field.focus_handle(cx), cx);
        });
        Self {
            scope: Scope::All,
            family: family::Picker::new(&saved, window, cx),
            font: font::Control::new(&saved, window, cx),
            saved,
            field,
            focus,
            _events: [input, restore],
        }
    }

    fn results(
        &self,
        query: &str,
        prefs: &Preferences,
    ) -> impl Iterator<Item = (&'static Section, Item)> {
        SECTIONS
            .iter()
            .filter(|section| {
                matches!(self.scope, Scope::All | Scope::Modified) || self.scope == section.scope
            })
            .flat_map(|section| section.items.iter().map(move |&item| (section, item)))
            .filter(move |(section, item)| {
                let visible = |row: Item| {
                    (self.scope != Scope::Modified || row.modified(prefs))
                        && row.matches(section.keywords, query)
                };
                // A filtered, disabled retention switch needs its enabling choice beside it.
                visible(*item)
                    || (*item == Item::Exit && prefs.close_on_exit && visible(Item::Keep))
            })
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
            window.focus_next(cx);
        }
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let scopes = [
            Scope::All,
            Scope::General,
            Scope::Terminal,
            Scope::Files,
            Scope::Modified,
        ];
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_action(cx.listener(Self::focus_result))
                    .child(
                        Input::new(&self.field)
                            .aria_label("搜索设置")
                            .small()
                            .prefix(Icon::new(IconName::Search).small())
                            .cleanable(true),
                    ),
            )
            .child(
                ButtonGroup::new("setting-scope")
                    .small()
                    .children(scopes.map(|scope| {
                        Button::new(scope.title())
                            .label(scope.title())
                            .tab_index(1)
                            .selected(self.scope == scope)
                            .on_click(cx.listener(move |panel, _, _, cx| {
                                panel.scope = scope;
                                cx.notify();
                            }))
                    })),
            )
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().height < px(540.);
        let query = self.field.read(cx).value().to_lowercase();
        let panel = div()
            .id("settings-panel")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .capture_key_down(cx.listener(Self::search))
            .on_action(cx.listener(Self::clear_search))
            .child(self.toolbar(cx).flex_none());
        let prefs = preferences(cx);
        let mut body = div()
            .id("settings-results")
            .h(height(window) - px(86.))
            .pr_2();
        let mut previous = None;
        for (section, item) in self.results(&query, prefs) {
            if previous != Some(section.scope) {
                let mut header = div().flex().items_center().gap_1p5();
                if !compact {
                    header = header
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::new(section.icon).small())
                        .child(section.scope.title());
                }
                body = body.child(
                    header
                        .mt(if compact { px(5.) } else { px(12.) })
                        .mb_1()
                        .child(div().flex_1().h_px().bg(cx.theme().border)),
                );
                previous = Some(section.scope);
            }
            body = body.child(
                item.row(prefs, &self.family, &self.font, &self.saved, cx)
                    .my(if compact { px(0.) } else { px(2.) }),
            );
        }
        if previous.is_none() {
            body = body.child(
                div()
                    .id("empty-settings")
                    .test_support()
                    .py_6()
                    .text_center()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        if self.scope == Scope::Modified && query.trim().is_empty() {
                            "暂无修改"
                        } else {
                            "未找到匹配的设置"
                        },
                    ),
            );
        }
        panel.child(body.overflow_y_scrollbar())
    }
}
