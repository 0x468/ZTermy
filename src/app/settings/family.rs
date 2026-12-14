use std::sync::OnceLock;

use dwrote::{FontCollection, FontFamily, FontStretch, FontStyle, FontWeight};
use gpui_kit::{
    component::{
        ActiveTheme, IndexPath, Sizable,
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
    *,
};

use super::{Preferences, SavedConnections, change, panel::Panel, theme};

fn monospaced(family: &FontFamily) -> bool {
    family
        .first_matching_font(FontWeight::Regular, FontStretch::Normal, FontStyle::Normal)
        .ok()
        .and_then(|face| face.is_monospace())
        == Some(true)
}

pub(super) fn available(name: &str) -> bool {
    FontCollection::system()
        .font_family_by_name(name)
        .ok()
        .flatten()
        .is_some_and(|family| monospaced(&family))
}

// Enumerate once, off the UI thread, without loading every face into GPUI's glyph cache.
fn families() -> &'static [SharedString] {
    static FAMILIES: OnceLock<Vec<SharedString>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        let mut names: Vec<SharedString> = FontCollection::system()
            .families_iter()
            .filter(monospaced)
            .filter_map(|family| family.family_name().ok().map(Into::into))
            .collect();
        names.sort_unstable_by_key(|name| name.to_lowercase());
        names
    })
}

type Choices = SearchableVec<SharedString>;

pub(super) struct Picker {
    select: Entity<SelectState<Choices>>,
    _events: [Subscription; 2],
}

impl Picker {
    pub(super) fn new(
        saved: &Entity<SavedConnections>,
        window: &mut Window,
        cx: &mut Context<Panel>,
    ) -> Self {
        let select = cx.new(|cx| {
            let current = theme::terminal_font(cx).clone();
            SelectState::new(
                SearchableVec::new(vec![current]),
                Some(IndexPath::default()),
                window,
                cx,
            )
            .searchable(true)
        });
        let list = cx.background_spawn(async { families().to_vec() });
        let picker = select.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let names = list.await;
            let _ = picker.update_in(cx, |state, window, cx| {
                state.set_items(SearchableVec::new(names), window, cx);
                state.set_selected_value(&theme::terminal_font(cx).clone(), window, cx);
            });
        })
        .detach();
        let saved = saved.clone();
        let edited = cx.subscribe_in(&select, window, move |_, _, event, window, cx| {
            if let SelectEvent::Confirm(Some(name)) = event
                && name != theme::terminal_font(cx)
            {
                let family = (name != &cx.theme().mono_font_family).then(|| name.clone());
                change(&saved, window, cx, |prefs| prefs.font_family = family);
            }
        });
        let picker = select.clone();
        let synced = cx.observe_global_in::<Preferences>(window, move |_, window, cx| {
            let current = theme::terminal_font(cx);
            if picker.read(cx).selected_value() != Some(current) {
                let name = current.clone();
                picker.update(cx, |state, cx| state.set_selected_value(&name, window, cx));
            }
        });
        Self {
            select,
            _events: [edited, synced],
        }
    }

    pub(super) fn view(&self) -> Select<Choices> {
        Select::new(&self.select)
            .id("font-family")
            .accessibility_label("终端字体")
            .search_placeholder("搜索等宽字体")
            .menu_max_h(px(216.))
            .small()
    }
}
