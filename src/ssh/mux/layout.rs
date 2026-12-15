//! Decode tmux's `#{window_layout}` without losing multi-child splits.
#[cfg(test)]
mod tests;

use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    str::FromStr,
};

use anyhow::{Context, Result, ensure};

use crate::terminal::GridSize;

const INVALID: &str = "tmux 窗口布局无效";
const WINDOW_MAXIMUM: u16 = 10_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Axis {
    Columns = 0,
    Rows = 1,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Cell {
    Pane(u32),
    Split(Axis, Vec<Layout>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Layout {
    // tmux allows one-column panes, below GridSize's local minimum.
    extent: [u16; 2],
    cell: Cell,
}

struct Demand {
    size: [u16; 2],
    minimum: [u16; 2],
}

// A shorter neighbor can constrain an entire stack. Reserve all its borders
// and pane minima, then share the remaining cells without losing a rounding row.
fn fit(children: &mut [Demand], axis: usize, span: u16) {
    let mut available = usize::from(span).saturating_sub(children.len() - 1);
    let mut requested = 0;
    for child in children.iter() {
        available = available.saturating_sub(usize::from(child.minimum[axis]));
        requested += usize::from(child.size[axis] - child.minimum[axis]);
    }
    if requested <= available {
        return;
    }
    for child in children {
        if requested == 0 {
            break;
        }
        let extra = usize::from(child.size[axis] - child.minimum[axis]);
        let share = (available * extra + requested / 2) / requested;
        child.size[axis] = child.minimum[axis] + share as u16;
        requested -= extra;
        available -= share;
    }
}

impl Layout {
    pub fn cell(&self) -> &Cell {
        &self.cell
    }

    pub fn span(&self, axis: Axis) -> u16 {
        self.extent[axis as usize]
    }

    pub fn panes(&self) -> Vec<u32> {
        let mut panes = Vec::new();
        self.collect(&mut panes);
        panes
    }

    fn collect(&self, panes: &mut Vec<u32>) {
        match &self.cell {
            Cell::Pane(id) => panes.push(*id),
            Cell::Split(_, children) => {
                for child in children {
                    child.collect(panes);
                }
            }
        }
    }

    pub fn size(&self, pane: u32) -> Option<GridSize> {
        match &self.cell {
            Cell::Pane(id) => (*id == pane).then(|| GridSize::new(self.extent[0], self.extent[1])),
            Cell::Split(_, children) => children.iter().find_map(|child| child.size(pane)),
        }
    }

    pub fn window_size(&self, sizes: &HashMap<u32, GridSize>) -> GridSize {
        let [cols, rows] = self.measure(sizes).size;
        GridSize::new(cols, rows)
    }

    fn measure(&self, sizes: &HashMap<u32, GridSize>) -> Demand {
        match &self.cell {
            Cell::Pane(id) => {
                let size = sizes
                    .get(id)
                    .map_or(self.extent, |size| [size.cols, size.rows])
                    .map(|span| span.clamp(1, WINDOW_MAXIMUM));
                Demand {
                    size,
                    minimum: [size[0].min(2), 1],
                }
            }
            Cell::Split(axis, children) => {
                let along = *axis as usize;
                let across = 1 - along;
                let mut demand = children[0].measure(sizes);
                for child in &children[1..] {
                    let next = child.measure(sizes);
                    demand.minimum[along] =
                        (demand.minimum[along] + 1 + next.minimum[along]).min(WINDOW_MAXIMUM);
                    demand.minimum[across] = demand.minimum[across].max(next.minimum[across]);
                    demand.size[along] =
                        (demand.size[along] + 1 + next.size[along]).min(WINDOW_MAXIMUM);
                    // Shared rows or columns must fit even the largest local font.
                    demand.size[across] = demand.size[across].min(next.size[across]);
                }
                demand.size[across] = demand.size[across].max(demand.minimum[across]);
                demand
            }
        }
    }

    pub fn resize_commands(&self, window: u32, sizes: &HashMap<u32, GridSize>) -> String {
        let grid = self.window_size(sizes);
        let mut commands = format!(
            "resize-window -t @{window} -x {} -y {}\n",
            grid.cols, grid.rows
        );
        self.resize_children(sizes, [grid.cols, grid.rows], &mut commands);
        commands
    }

    fn resize_children(
        &self,
        sizes: &HashMap<u32, GridSize>,
        available: [u16; 2],
        commands: &mut String,
    ) {
        let Cell::Split(axis, children) = &self.cell else {
            return;
        };
        let flag = match axis {
            Axis::Columns => 'x',
            Axis::Rows => 'y',
        };
        let along = *axis as usize;
        let mut demands: Vec<_> = children.iter().map(|child| child.measure(sizes)).collect();
        fit(&mut demands, along, available[along]);
        // Resize outer boundaries first. Each child takes space from the next,
        // and the last child fills the remainder.
        let (last, preceding) = children.split_last().unwrap();
        for (i, child) in preceding.iter().enumerate() {
            let (index, id) = if let Some(id) = child.target(*axis) {
                (i, id)
            } else if i + 1 == preceding.len()
                && let Some(id) = last.target(*axis)
            {
                // The last pane can also move the boundary just before it.
                (i + 1, id)
            } else {
                continue;
            };
            let span = demands[index].size[along];
            writeln!(commands, "resize-pane -t %{id} -{flag} {span}").unwrap();
        }
        for (child, demand) in children.iter().zip(demands) {
            let mut assigned = available;
            assigned[along] = demand.size[along];
            child.resize_children(sizes, assigned, commands);
        }
    }

    // resize-pane stops at the nearest ancestor split on the requested axis.
    fn target(&self, axis: Axis) -> Option<u32> {
        match &self.cell {
            Cell::Pane(id) => Some(*id),
            Cell::Split(inner, _) if *inner == axis => None,
            Cell::Split(_, children) => children.iter().find_map(|child| child.target(axis)),
        }
    }
}

impl FromStr for Layout {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        let (prefix, rest) = value.split_once(',').context(INVALID)?;
        ensure!(
            prefix.len() == 4
                && prefix.bytes().all(|b| b.is_ascii_hexdigit())
                && u16::from_str_radix(prefix, 16)? == checksum(rest),
            INVALID
        );
        let mut parser = Parser {
            rest,
            panes: HashSet::new(),
        };
        let root = parser.node([0, 0], 0)?;
        ensure!(parser.rest.is_empty(), INVALID);
        Ok(root)
    }
}

fn checksum(body: &str) -> u16 {
    body.bytes().fold(0u16, |sum, byte| {
        sum.rotate_right(1).wrapping_add(u16::from(byte))
    })
}

struct Parser<'a> {
    rest: &'a str,
    panes: HashSet<u32>,
}

impl Parser<'_> {
    fn number<T: FromStr>(&mut self) -> Result<T> {
        let digits = self.rest.bytes().take_while(u8::is_ascii_digit).count();
        let (value, rest) = self.rest.split_at(digits);
        self.rest = rest;
        value.parse().ok().context(INVALID)
    }

    fn consume(&mut self, token: char) -> bool {
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn node(&mut self, origin: [u16; 2], depth: usize) -> Result<Layout> {
        ensure!(depth <= 64, INVALID);
        let cols = self.number::<u16>()?;
        ensure!(self.consume('x'), INVALID);
        let rows = self.number::<u16>()?;
        let extent = [cols, rows];
        ensure!(
            extent.iter().all(|n| (1..=WINDOW_MAXIMUM).contains(n)),
            INVALID
        );
        for position in origin {
            ensure!(
                self.consume(',') && self.number::<u16>()? == position,
                INVALID
            );
        }
        let cell = if self.consume(',') {
            let id = self.number()?;
            ensure!(self.panes.insert(id), INVALID);
            Cell::Pane(id)
        } else {
            let (axis, close) = if self.consume('{') {
                (Axis::Columns, '}')
            } else {
                ensure!(self.consume('['), INVALID);
                (Axis::Rows, ']')
            };
            let mut children = Vec::new();
            let along = axis as usize;
            let across = 1 - along;
            let mut next = origin;
            let end = origin[along].checked_add(extent[along]).context(INVALID)?;
            loop {
                let child = self.node(next, depth + 1)?;
                ensure!(child.extent[across] == extent[across], INVALID);
                next[along] = next[along]
                    .checked_add(child.extent[along])
                    .context(INVALID)?;
                children.push(child);
                if self.consume(close) {
                    ensure!(children.len() >= 2 && next[along] == end, INVALID);
                    break;
                }
                ensure!(self.consume(',') && next[along] < end, INVALID);
                next[along] += 1;
            }
            Cell::Split(axis, children)
        };
        Ok(Layout { extent, cell })
    }
}
