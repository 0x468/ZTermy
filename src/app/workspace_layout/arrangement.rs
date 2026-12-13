use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::app::splits::GAP;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(in crate::app) enum Tool {
    Hosts,
    Files,
    Transfers,
}

impl Tool {
    pub const fn all() -> [Self; 3] {
        [Self::Hosts, Self::Files, Self::Transfers]
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Hosts => "主机目录",
            Self::Files => "远端文件",
            Self::Transfers => "文件传输",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) enum Dock {
    Left,
    Right,
    Bottom,
}

impl Dock {
    pub const ALL: [Self; 3] = [Self::Left, Self::Right, Self::Bottom];

    pub fn vertical(self) -> bool {
        self == Self::Bottom
    }

    pub fn min_size(self) -> Pixels {
        px(if self.vertical() { 144. } else { 260. })
    }

    fn limit(self) -> Pixels {
        px(if self.vertical() { 520. } else { 640. })
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(in crate::app) struct PanelLayout {
    positions: [Dock; 3],
    open: [bool; 3],
    collapsed: [bool; 3],
    #[serde(default = "Tool::all")]
    order: [Tool; 3],
    recent: [Tool; 3],
    sizes: [f32; 3],
    pub status: bool,
}

impl Default for PanelLayout {
    fn default() -> Self {
        Self {
            positions: [Dock::Right, Dock::Left, Dock::Bottom],
            open: [false; 3],
            collapsed: [false; 3],
            order: Tool::all(),
            recent: Tool::all(),
            sizes: [310., 268., 196.],
            status: true,
        }
    }
}

impl PanelLayout {
    pub(in crate::app) fn validate(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(
            Tool::all()
                .iter()
                .all(|tool| self.recent.contains(tool) && self.order.contains(tool)),
            "面板顺序无效"
        );
        for dock in Dock::ALL {
            self.resize(dock, self.size(dock).clamp(dock.min_size(), dock.limit()));
        }
        Ok(())
    }

    pub(super) fn size(self, dock: Dock) -> Pixels {
        px(self.sizes[dock as usize])
    }

    pub(super) fn resize(&mut self, dock: Dock, size: Pixels) {
        self.sizes[dock as usize] = size.into();
    }

    pub(super) fn position(self, tool: Tool) -> Dock {
        self.positions[tool as usize]
    }

    pub(super) fn tabs(self, dock: Option<Dock>) -> impl Iterator<Item = Tool> + Clone {
        self.order.into_iter().filter(move |&tool| {
            self.visible(tool) && dock.is_none_or(|d| self.position(tool) == d)
        })
    }

    // The slot is measured before removing the dragged tab. Only move that tab,
    // keeping collapsed tools and the remote pane of a local shell in the order.
    pub(super) fn insert(self, tool: Tool, dock: Dock, slot: usize, ssh: bool) -> Option<Self> {
        let tabs = self.available(ssh).tabs(Some(dock));
        if tabs
            .clone()
            .position(|t| t == tool)
            .is_some_and(|from| slot == from || slot == from + 1)
        {
            return None;
        }
        let index = |t| self.order.iter().position(|&item| item == t).unwrap();
        let mut next = self.place(tool, dock);
        let dest = match tabs.clone().nth(slot) {
            Some(before) => index(before),
            None => match tabs.last() {
                Some(last) => index(last) + 1,
                None => return Some(next),
            },
        };
        let from = index(tool);
        if from < dest {
            next.order[from..dest].rotate_left(1);
        } else {
            next.order[dest..=from].rotate_right(1);
        }
        Some(next)
    }

    pub(super) fn visible(self, tool: Tool) -> bool {
        self.open[tool as usize] && !self.collapsed[self.position(tool) as usize]
    }

    pub(super) fn toggle_dock(mut self, dock: Dock, ssh: bool) -> Option<Self> {
        let layout = self.available(ssh);
        if layout.selected(Some(dock)).is_some() {
            self.collapsed[dock as usize] = true;
            return Some(self);
        }
        let tool = self
            .recent
            .into_iter()
            .filter(|&t| (t != Tool::Files || ssh) && self.position(t) == dock)
            .min_by_key(|&t| !self.open[t as usize])?;
        Some(self.place(tool, dock))
    }

    pub(super) fn dock_open(self, dock: Dock) -> bool {
        self.selected(Some(dock)).is_some()
    }

    pub(super) fn toggle(mut self, tool: Tool) -> Self {
        if self.visible(tool) {
            self.open[tool as usize] = false;
            self
        } else {
            self.place(tool, self.position(tool))
        }
    }

    pub(super) fn place(mut self, tool: Tool, dock: Dock) -> Self {
        self.positions[tool as usize] = dock;
        self.collapsed[dock as usize] = false;
        self.open[tool as usize] = true;
        let index = self.recent.iter().position(|&t| t == tool).unwrap();
        self.recent[..=index].rotate_right(1);
        self
    }

    pub(super) fn selected(self, dock: Option<Dock>) -> Option<Tool> {
        self.recent
            .into_iter()
            .find(|&t| self.visible(t) && dock.is_none_or(|d| d == self.position(t)))
    }

    pub(super) fn files_selected(self) -> bool {
        self.selected_in_dock(Tool::Files)
    }

    pub(super) fn selected_in_dock(self, tool: Tool) -> bool {
        self.selected(Some(self.position(tool))) == Some(tool)
    }

    // The SSH status button, Escape and terminal paths can also change the file view.
    pub(in crate::app) fn sync_files(&mut self, open: bool) {
        if open && !self.files_selected() {
            *self = self.place(Tool::Files, self.position(Tool::Files));
        } else if !open && self.files_selected() {
            self.open[Tool::Files as usize] = false;
        }
    }

    pub(super) fn available(mut self, ssh: bool) -> Self {
        self.open[Tool::Files as usize] &= ssh;
        self
    }

    pub(in crate::app) fn empty(self) -> bool {
        self.compact().is_none()
    }

    pub(super) fn pure(self, ssh: bool) -> bool {
        self.available(ssh).empty() && (!ssh || !self.status)
    }

    pub(super) fn toggle_status(mut self) -> Self {
        self.status = !self.status;
        self
    }

    pub(super) fn hide(mut self) -> Self {
        self.status = false;
        self.open = [false; 3];
        self
    }

    pub(super) fn compact(self) -> Option<Tool> {
        self.selected(None)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Region {
    pub dock: Dock,
    pub tool: Tool,
    pub size: Pixels,
    pub max: Pixels,
}

#[derive(Clone, Copy)]
pub(super) struct Plan {
    pub regions: [Option<Region>; 3],
}

impl Plan {
    pub fn new(layout: PanelLayout, area: Size<Pixels>) -> Self {
        let mut remaining = area.width - px(240.);
        let mut regions = Dock::ALL.map(|dock| {
            let tool = layout.selected(Some(dock))?;
            let max = if dock.vertical() {
                area.height - px(150.)
            } else {
                (area.width * 0.45).floor()
            }
            .clamp(dock.min_size(), dock.limit());
            let size = layout.size(dock).min(max);
            if !dock.vertical() {
                remaining -= size;
            }
            Some(Region {
                dock,
                tool,
                size,
                max,
            })
        });
        // Preserve the requested widths outside this projection. Squeeze the
        // wider side first and keep enough space to operate the terminal.
        if let [Some(left), Some(right), _] = &mut regions {
            if remaining < px(0.) {
                let total = left.size + right.size + remaining;
                let half = (total * 0.5).floor();
                left.size = left.size.min(half).max(total - right.size);
                right.size = total - left.size;
            }
            left.max = left.max.min(area.width - right.size - px(240.));
            right.max = right.max.min(area.width - left.size - px(240.));
        }
        Self { regions }
    }

    pub fn rect(&self, dock: Dock, area: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        let extent = self.regions[dock as usize]?.size;
        let side = |d: Dock| self.regions[d as usize].map_or(px(0.), |r| r.size);
        Some(match dock {
            Dock::Left => Bounds::new(area.origin, size(extent - GAP, area.size.height)),
            Dock::Right => Bounds::new(
                point(area.right() - extent + GAP, area.top()),
                size(extent - GAP, area.size.height),
            ),
            Dock::Bottom => Bounds::new(
                point(area.left() + side(Dock::Left), area.bottom() - extent + GAP),
                size(
                    area.size.width - side(Dock::Left) - side(Dock::Right),
                    extent - GAP,
                ),
            ),
        })
    }
}
