use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use arrayvec::ArrayVec;
use bitflags::bitflags;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::graphics::GraphicsCell;
use crate::grid::{self, GridCell};
use crate::index::Column;
use crate::vte::ansi::{Color, Hyperlink as VteHyperlink, NamedColor};

/// Maximum number of zerowidth characters to retain per grid cell.
///
/// This enforces an upper bound on memory usage per cell, to ensure
/// malicous applications cannot use this as a DoS vector.
const MAX_ZEROWIDTH_CHARS: usize = 9;

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    #[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
    pub struct Flags: u16 {
        const INVERSE                   = 0b0000_0000_0000_0001;
        const BOLD                      = 0b0000_0000_0000_0010;
        const ITALIC                    = 0b0000_0000_0000_0100;
        const BOLD_ITALIC               = 0b0000_0000_0000_0110;
        const UNDERLINE                 = 0b0000_0000_0000_1000;
        const WRAPLINE                  = 0b0000_0000_0001_0000;
        const WIDE_CHAR                 = 0b0000_0000_0010_0000;
        const WIDE_CHAR_SPACER          = 0b0000_0000_0100_0000;
        const DIM                       = 0b0000_0000_1000_0000;
        const DIM_BOLD                  = 0b0000_0000_1000_0010;
        const HIDDEN                    = 0b0000_0001_0000_0000;
        const STRIKEOUT                 = 0b0000_0010_0000_0000;
        const LEADING_WIDE_CHAR_SPACER  = 0b0000_0100_0000_0000;
        const DOUBLE_UNDERLINE          = 0b0000_1000_0000_0000;
        const UNDERCURL                 = 0b0001_0000_0000_0000;
        const DOTTED_UNDERLINE          = 0b0010_0000_0000_0000;
        const DASHED_UNDERLINE          = 0b0100_0000_0000_0000;
        const GRAPHICS                  = 0b1000_0000_0000_0000;
        const ALL_UNDERLINES            = Self::UNDERLINE.bits() | Self::DOUBLE_UNDERLINE.bits()
                                        | Self::UNDERCURL.bits() | Self::DOTTED_UNDERLINE.bits()
                                        | Self::DASHED_UNDERLINE.bits();
    }
}

/// Counter for hyperlinks without explicit ID.
static HYPERLINK_ID_SUFFIX: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Hyperlink {
    inner: Arc<HyperlinkInner>,
}

impl Hyperlink {
    pub fn new<T: ToString>(id: Option<T>, uri: String) -> Self {
        let inner = Arc::new(HyperlinkInner::new(id, uri));
        Self { inner }
    }

    pub fn id(&self) -> &str {
        &self.inner.id
    }

    pub fn uri(&self) -> &str {
        &self.inner.uri
    }
}

impl From<VteHyperlink> for Hyperlink {
    fn from(value: VteHyperlink) -> Self {
        Self::new(value.id, value.uri)
    }
}

impl From<Hyperlink> for VteHyperlink {
    fn from(val: Hyperlink) -> Self {
        VteHyperlink { id: Some(val.id().to_owned()), uri: val.uri().to_owned() }
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
struct HyperlinkInner {
    /// Identifier for the given hyperlink.
    id: String,

    /// Resource identifier of the hyperlink.
    uri: String,
}

impl HyperlinkInner {
    pub fn new<T: ToString>(id: Option<T>, uri: String) -> Self {
        let id = match id {
            Some(id) => id.to_string(),
            None => {
                let mut id = HYPERLINK_ID_SUFFIX.fetch_add(1, Ordering::Relaxed).to_string();
                id.push_str("_alacritty");
                id
            },
        };

        Self { id, uri }
    }
}

/// Trait for determining if a reset should be performed.
pub trait ResetDiscriminant<T> {
    /// Value based on which equality for the reset will be determined.
    fn discriminant(&self) -> T;
}

impl<T: Copy> ResetDiscriminant<T> for T {
    fn discriminant(&self) -> T {
        *self
    }
}

impl ResetDiscriminant<Color> for Cell {
    fn discriminant(&self) -> Color {
        self.bg
    }
}

/// Dynamically allocated cell content.
///
/// This storage is reserved for cell attributes which are rarely set. This allows reducing the
/// allocation required ahead of time for every cell, with some additional overhead when the extra
/// storage is actually required.
#[derive(Default, Debug, Clone, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct CellExtra {
    zerowidth: ArrayVec<char, MAX_ZEROWIDTH_CHARS>,
    underline_color: Option<Color>,
    hyperlink: Option<Hyperlink>,

    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    graphics: Option<GraphicsCell>,
}

/// Colors are shared by a run of linked or decorated characters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct CellColors {
    pub fg: Color,
    pub bg: Color,
}

/// Keep the character inline in both variants. Writing the next character
/// from the cursor template must not copy its hyperlink or underline data.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[repr(u16)]
pub enum Cell {
    Plain(Flags, char, CellColors),
    Extended(Flags, char, Arc<(CellColors, CellExtra)>),
}

impl std::ops::Deref for Cell {
    type Target = CellColors;

    #[inline]
    fn deref(&self) -> &CellColors {
        match self {
            Cell::Plain(_, _, attributes) => attributes,
            Cell::Extended(_, _, data) => &data.0,
        }
    }
}

impl std::ops::DerefMut for Cell {
    #[inline]
    fn deref_mut(&mut self) -> &mut CellColors {
        match self {
            Cell::Plain(_, _, attributes) => attributes,
            Cell::Extended(_, _, data) => &mut Arc::make_mut(data).0,
        }
    }
}

impl Default for Cell {
    #[inline]
    fn default() -> Cell {
        Cell::from(Color::Named(NamedColor::Background))
    }
}

impl Cell {
    /// Write plain text in place and share extended attributes with the cursor.
    #[inline]
    pub(super) fn write(&mut self, template: &Self, c: char) {
        match (self, template) {
            (Cell::Plain(flags, glyph, colors), Cell::Plain(new_flags, _, new_colors)) => {
                *flags = *new_flags;
                *glyph = c;
                *colors = *new_colors;
            },
            (cell, Cell::Plain(flags, _, colors)) => *cell = Cell::Plain(*flags, c, *colors),
            (cell, Cell::Extended(flags, _, data)) => {
                *cell = Cell::Extended(*flags, c, data.clone());
            },
        }
    }

    #[inline]
    pub fn character(&self) -> char {
        match self {
            Self::Plain(_, c, _) | Self::Extended(_, c, _) => *c,
        }
    }

    #[inline]
    pub fn set_character(&mut self, character: char) {
        match self {
            Self::Plain(_, c, _) | Self::Extended(_, c, _) => *c = character,
        }
    }

    #[inline]
    pub fn flags(&self) -> Flags {
        *GridCell::flags(self)
    }

    #[inline]
    pub fn flags_mut(&mut self) -> &mut Flags {
        GridCell::flags_mut(self)
    }

    #[inline]
    fn extra(&self) -> Option<&CellExtra> {
        match self {
            Cell::Plain(..) => None,
            Cell::Extended(_, _, data) => Some(&data.1),
        }
    }

    #[inline]
    fn update_extra(&mut self, update: impl FnOnce(&mut CellExtra)) {
        match self {
            Cell::Plain(flags, c, attributes) => {
                let mut extra = CellExtra::default();
                update(&mut extra);
                *self = Cell::Extended(*flags, *c, Arc::new((*attributes, extra)));
            },
            Cell::Extended(_, _, data) => update(&mut Arc::make_mut(data).1),
        }
    }

    /// Zerowidth characters stored in this cell.
    #[inline]
    pub fn zerowidth(&self) -> Option<&[char]> {
        let marks = &self.extra()?.zerowidth;
        (!marks.is_empty()).then_some(marks.as_slice())
    }

    #[inline]
    pub fn push_zerowidth(&mut self, character: char) {
        self.update_extra(|extra| {
            let _ = extra.zerowidth.try_push(character);
        });
    }

    #[inline]
    pub fn graphics(&self) -> Option<&GraphicsCell> {
        self.extra()?.graphics.as_ref()
    }

    #[inline]
    pub fn take_graphics(&mut self) -> Option<GraphicsCell> {
        match self {
            Cell::Extended(_, _, data) if data.1.graphics.is_some() => {
                Arc::make_mut(data).1.graphics.take()
            },
            _ => None,
        }
    }

    #[inline]
    pub fn set_graphics(&mut self, graphics_cell: GraphicsCell) {
        self.update_extra(|extra| extra.graphics = Some(graphics_cell));
        self.flags_mut().insert(Flags::GRAPHICS);
    }

    #[inline(never)]
    pub fn clear_wide(&mut self) {
        self.flags_mut().remove(Flags::WIDE_CHAR);
        if self.zerowidth().is_some() {
            self.update_extra(|extra| extra.zerowidth.clear());
        }
        self.set_character(' ');
    }

    pub fn set_underline_color(&mut self, color: Option<Color>) {
        if color.is_none() && self.extra().is_none_or(|extra| {
            extra.zerowidth.is_empty() && extra.hyperlink.is_none() && extra.graphics.is_none()
        }) {
            *self = Cell::Plain(self.flags(), self.character(), **self);
        } else {
            self.update_extra(|extra| extra.underline_color = color);
        }
    }

    #[inline]
    pub fn underline_color(&self) -> Option<Color> {
        self.extra()?.underline_color
    }

    pub fn set_hyperlink(&mut self, hyperlink: Option<Hyperlink>) {
        if hyperlink.is_none() && self.extra().is_none_or(|extra| {
            extra.zerowidth.is_empty() && extra.underline_color.is_none() && extra.graphics.is_none()
        }) {
            *self = Cell::Plain(self.flags(), self.character(), **self);
        } else {
            self.update_extra(|extra| extra.hyperlink = hyperlink);
        }
    }

    #[inline]
    pub fn hyperlink(&self) -> Option<Hyperlink> {
        self.extra()?.hyperlink.clone()
    }
}

impl GridCell for Cell {
    #[inline]
    fn is_empty(&self) -> bool {
        (self.character() == ' ' || self.character() == '\t')
            && self.bg == Color::Named(NamedColor::Background)
            && self.fg == Color::Named(NamedColor::Foreground)
            && !self.flags().intersects(
                Flags::INVERSE
                    | Flags::ALL_UNDERLINES
                    | Flags::STRIKEOUT
                    | Flags::WRAPLINE
                    | Flags::WIDE_CHAR_SPACER
                    | Flags::LEADING_WIDE_CHAR_SPACER
                    | Flags::GRAPHICS,
            )
            && self.zerowidth().is_none()
    }

    #[inline]
    fn flags(&self) -> &Flags {
        match self {
            Cell::Plain(flags, ..) | Cell::Extended(flags, ..) => flags,
        }
    }

    #[inline]
    fn flags_mut(&mut self) -> &mut Flags {
        match self {
            Cell::Plain(flags, ..) | Cell::Extended(flags, ..) => flags,
        }
    }

    #[inline]
    fn reset(&mut self, template: &Self) {
        *self = Cell::from(template.bg);
    }
}

impl From<Color> for Cell {
    #[inline]
    fn from(color: Color) -> Self {
        Self::Plain(Flags::empty(), ' ', CellColors {
            fg: Color::Named(NamedColor::Foreground),
            bg: color,
        })
    }
}

/// Get the length of occupied cells in a line.
pub trait LineLength {
    /// Calculate the occupied line length.
    fn line_length(&self) -> Column;
}

impl LineLength for grid::Row<Cell> {
    fn line_length(&self) -> Column {
        let mut length = Column(0);

        if self[Column(self.len() - 1)].flags().contains(Flags::WRAPLINE) {
            return Column(self.len());
        }

        for (index, cell) in self[..].iter().rev().enumerate() {
            if cell.character() != ' ' || cell.zerowidth().is_some() {
                length = Column(self.len() - index);
                break;
            }
        }

        length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::mem;

    use crate::grid::Row;
    use crate::index::Column;

    #[test]
    fn cell_size_is_below_cap() {
        // Expected cell size on 64-bit architectures.
        const EXPECTED_CELL_SIZE: usize = 16;

        // Ensure that cell size isn't growing by accident.
        assert!(mem::size_of::<Cell>() <= EXPECTED_CELL_SIZE);
    }

    #[test]
    fn line_length_works() {
        let mut row = Row::<Cell>::new(10);
        row[Column(5)].set_character('a');

        assert_eq!(row.line_length(), Column(6));
    }

    #[test]
    fn line_length_works_with_wrapline() {
        let mut row = Row::<Cell>::new(10);
        row[Column(9)].flags_mut().insert(super::Flags::WRAPLINE);

        assert_eq!(row.line_length(), Column(10));
    }
}
