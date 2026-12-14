use gpui_kit::{
    base::{Transition, TransitionState},
    component::ActiveTheme,
    prelude::FluentBuilder,
    *,
};

use super::{Dock, PanelLayout, Region, Tool};

#[derive(Default)]
struct Slot {
    shown: Option<(PanelLayout, Tool)>,
    transition: TransitionState<f32>,
}

#[derive(Clone, Copy)]
pub(super) struct Slide {
    pub layout: PanelLayout,
    pub tool: Tool,
    pub progress: f32,
    pub closing: bool,
}

impl Slide {
    // Scope the retained page to consecutive frames of this session and
    // breakpoint. Tab changes and restored layouts start at their final size.
    pub fn sample(
        session: EntityId,
        dock: Option<Dock>,
        layout: PanelLayout,
        active: Option<Tool>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Self> {
        let key = match dock {
            Some(Dock::Left) => "slide-left",
            Some(Dock::Right) => "slide-right",
            Some(Dock::Bottom) => "slide-bottom",
            None => "slide-compact",
        };
        let slot = window.use_keyed_state((key, session), cx, |_, _| Slot::default());
        slot.update(cx, |slot, cx| {
            let motion = cx.theme().motion_tokens();
            let policy = Transition::new(motion.duration_normal).easing(motion.easing_move.clone());
            let progress = slot
                .transition
                .sample(f32::from(active.is_some()), policy, window, cx)
                .value;
            if let Some(tool) = active {
                slot.shown = Some((layout, tool));
            } else if progress == 0.
                || slot
                    .shown
                    .is_some_and(|(_, tool)| dock.is_some_and(|d| layout.position(tool) != d))
            {
                // A moved view must never be mounted in two docks.
                slot.shown = None;
            }
            let (layout, tool) = slot.shown?;
            Some(Self {
                layout,
                tool,
                progress,
                closing: active.is_none(),
            })
        })
    }

    pub fn moving(self) -> bool {
        self.closing || self.progress < 1.
    }

    // Move a full-size panel behind a clipping edge. Its children don't
    // cross responsive breakpoints while it is being revealed.
    pub fn clip(self, panel: Div, region: Region) -> Div {
        if !self.moving() {
            return panel;
        }
        let extent = self.extent(region);
        let panel = panel.absolute();
        div()
            .relative()
            .overflow_hidden()
            .flex_shrink_0()
            .map(|clip| match region.dock {
                Dock::Left => clip.w(extent).child(panel.right_0().h_full()),
                Dock::Right => clip.w(extent).child(panel.left_0().h_full()),
                Dock::Bottom => clip.h(extent).child(panel.top_0().w_full()),
            })
            .when(self.closing, Self::shield)
    }

    pub fn extent(self, region: Region) -> Pixels {
        (region.size * self.progress).round()
    }

    pub fn shield(layer: Div) -> Div {
        layer.child(div().absolute().top_0().left_0().size_full().occlude())
    }
}
