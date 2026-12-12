use gpui_kit::{component::ActiveTheme, *};

use super::{FIT_TAB_WIDTH, Workspace};

const MAX_TAB_WIDTH: Pixels = px(320.);
const MIN_TAB_WIDTH: Pixels = px(118.);

#[derive(Clone, Copy, PartialEq)]
pub(in crate::app) struct TabSizing {
    strip: Pixels,
    pub(super) limit: Pixels,
    pub(super) fixed_slots: Option<usize>,
}

impl TabSizing {
    pub(in crate::app) fn new(strip: Pixels) -> Self {
        Self {
            strip,
            limit: MAX_TAB_WIDTH,
            fixed_slots: None,
        }
    }
}

impl Workspace {
    fn tab_width(&self, strip: Pixels, gap: Pixels, cx: &App) -> TabSizing {
        // Kit's folder tabs leave room for a curve at each end and a gap between tabs.
        let curve = cx.theme().radius_lg.min(cx.theme().font_size * (2. / 3.));
        let span = strip - curve * 2. + gap;
        let slots = (span / (MIN_TAB_WIDTH + gap))
            .floor()
            .clamp(1., self.tabs.len() as f32);
        let share = (span / slots - gap).floor().min(MAX_TAB_WIDTH);
        // When overflowing, even short labels occupy a full slot. Otherwise a
        // fragment of the preceding tab leaks into the viewport next to them.
        let uniform = share < FIT_TAB_WIDTH || slots < self.tabs.len() as f32;
        let sizing = TabSizing {
            strip,
            limit: share,
            fixed_slots: uniform.then_some(slots as usize),
        };
        if uniform || share >= MAX_TAB_WIDTH {
            return sizing;
        }

        // Only tabs narrower than their share can donate space. Use Kit's actual
        // layout so icons, numbers and font metrics are counted without shaping twice.
        let mut spare = px(0.);
        let mut recipients = self.tabs.len();
        let items = (0..self.tabs.len()).map_while(|i| self.tab_scroll.bounds_for_item(i));
        for item in items {
            // A fractional display scale can round a capped tab down by a pixel.
            let actual = item.size.width + px(1.);
            if actual < share.min(self.tab_sizing.limit) {
                spare += share - actual;
                recipients -= 1;
            }
        }
        if recipients == 0 {
            return sizing;
        }
        let limit = (share + (spare / recipients as f32).floor()).min(MAX_TAB_WIDTH);
        TabSizing { limit, ..sizing }
    }

    pub(super) fn size_tab_strip(
        owner: &Entity<Self>,
        strip: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        let this = owner.read(cx);
        if this.hold_tab_slots && this.tab_sizing.strip == strip {
            return;
        }
        let gap = window.rem_size() * 0.25;
        let next = this.tab_width(strip, gap, cx);
        if this.tab_sizing == next {
            return;
        }

        // Keep the first visible task, not its old pixel offset. Only snap on a
        // layout change so edge scrolling stays continuous while dragging.
        let target = this.target_tab();
        if let Some(slots) = next.fixed_slots {
            let offset = this.tab_scroll.offset();
            let first = (-offset.x / (this.tab_sizing.limit + gap)).round() as usize;
            let first = first.clamp(
                (target + 1).saturating_sub(slots),
                target.min(this.tabs.len() - slots),
            );
            this.tab_scroll
                .set_offset(point(-(next.limit + gap) * first, offset.y));
        }
        this.tab_scroll.scroll_to_item(target);
        owner.update(cx, |this, cx| {
            this.tab_sizing = next;
            this.hold_tab_slots = false;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        });
    }
}
