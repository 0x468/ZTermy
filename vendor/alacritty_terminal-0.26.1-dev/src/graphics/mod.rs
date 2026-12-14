//! This module implements the logic to manage graphic items included in a
//! `Grid` instance.

// ztermy: bound decoded pixels at insertion. The GPUI renderer uses live
// grid cells for clipping, so it does not need per-cell texture erases.
mod queue;
pub mod sixel;

use std::cmp;
use std::collections::HashSet;
use std::fmt::Write;
use std::sync::{Arc, Weak};

#[cfg(feature = "serde")]
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use parking_lot::Mutex;
use smallvec::SmallVec;

use crate::event::{Event, EventListener};
use crate::grid::Dimensions;
use crate::index::{Column, Line};
use crate::term::{Term, TermMode};
use crate::vte::Params;
use crate::vte::ansi::{Handler, Rgb};
use self::queue::TextureQueue;
pub use self::queue::UpdateQueues;

/// Max allowed dimensions (width, height) for the graphic, in pixels.
pub const MAX_GRAPHIC_DIMENSIONS: [usize; 2] = [4096, 4096];

/// Max. number of graphics stored in a single cell.
const MAX_GRAPHICS_PER_CELL: usize = 20;

/// Unique identifier for every graphic added to a grid.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Eq, PartialEq, Clone, Debug, Copy, Hash, PartialOrd, Ord)]
pub struct GraphicId(u64);

/// Reference to a texture stored in the display.
///
/// The last cell releases its pixels or retires the displayed texture.
#[derive(Clone, Debug)]
pub struct TextureRef {
    /// Graphic identifier.
    pub id: GraphicId,

    /// Width, in pixels, of the graphic.
    pub width: u16,

    /// Height, in pixels, of the graphic.
    pub height: u16,

    /// Height, in pixels, of the cell when the graphic was inserted.
    pub cell_height: usize,

    queue: Weak<Mutex<TextureQueue>>,
}

impl PartialEq for TextureRef {
    fn eq(&self, t: &Self) -> bool {
        self.id == t.id
    }
}

impl Eq for TextureRef {}

impl Drop for TextureRef {
    fn drop(&mut self) {
        if let Some(queue) = self.queue.upgrade() {
            queue.lock().remove(self.id);
        }
    }
}

/// A list of graphics in a single cell.
pub type GraphicsCell = SmallVec<[GraphicCell; 1]>;

/// Graphic data stored in a single cell.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GraphicCell {
    /// Texture to draw the graphic in this cell.
    pub texture: Arc<TextureRef>,

    /// Offset in the x direction.
    pub offset_x: u16,

    /// Offset in the y direction.
    pub offset_y: u16,
}

#[cfg(feature = "serde")]
#[derive(Serialize, Deserialize)]
struct GraphicCellSerde {
    texture: GraphicId,
    offset_x: u16,
    offset_y: u16,
    tex_width: u16,
    tex_height: u16,
    tex_cell_height: usize,
}

#[cfg(feature = "serde")]
impl<'de> Deserialize<'de> for GraphicCell {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let data = GraphicCellSerde::deserialize(deserializer)?;

        let texture = TextureRef {
            id: data.texture,
            width: data.tex_width,
            height: data.tex_height,
            cell_height: data.tex_cell_height,
            queue: Weak::new(),
        };

        let graphic_cell = GraphicCell {
            texture: Arc::new(texture),
            offset_x: data.offset_x,
            offset_y: data.offset_y,
        };

        Ok(graphic_cell)
    }
}

#[cfg(feature = "serde")]
impl Serialize for GraphicCell {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let data = GraphicCellSerde {
            texture: self.texture.id,
            offset_x: self.offset_x,
            offset_y: self.offset_y,
            tex_width: self.texture.width,
            tex_height: self.texture.height,
            tex_cell_height: self.texture.cell_height,
        };

        data.serialize(serializer)
    }
}

impl GraphicCell {
    /// Graphic identifier of the texture in this cell.
    #[inline]
    pub fn graphic_id(&self) -> GraphicId {
        self.texture.id
    }
}

/// Specifies the format of the pixel data.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Eq, PartialEq, Clone, Debug, Copy)]
pub enum ColorType {
    /// 3 bytes per pixel (red, green, blue).
    Rgb,

    /// 4 bytes per pixel (red, green, blue, alpha).
    Rgba,
}

/// Defines a single graphic read from the PTY.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Eq, PartialEq, Clone, Debug)]
pub struct GraphicData {
    /// Graphics identifier.
    pub id: GraphicId,

    /// Width, in pixels, of the graphic.
    pub width: usize,

    /// Height, in pixels, of the graphic.
    pub height: usize,

    /// Color type of the pixels.
    pub color_type: ColorType,

    /// Pixels data.
    pub pixels: Vec<u8>,

    /// Indicate if there are no transparent pixels.
    pub is_opaque: bool,
}

impl GraphicData {
    /// Check if the image may contain transparent pixels. If it returns
    /// `false`, it is guaranteed that there are no transparent pixels.
    #[inline]
    pub fn maybe_transparent(&self) -> bool {
        !self.is_opaque && self.color_type == ColorType::Rgba
    }

    /// Check if all pixels under a region are opaque.
    ///
    /// If the region exceeds the boundaries of the image it is considered as
    /// not filled.
    pub fn is_filled(&self, x: usize, y: usize, width: usize, height: usize) -> bool {
        // If there are pixels outside the picture we assume that the region is
        // not filled.
        if x + width >= self.width || y + height >= self.height {
            return false;
        }

        // Don't check actual pixels if the image does not contain an alpha
        // channel.
        if !self.maybe_transparent() {
            return true;
        }

        debug_assert!(self.color_type == ColorType::Rgba);

        for offset_y in y..y + height {
            let offset = offset_y * self.width * 4;
            let row = &self.pixels[offset..offset + width * 4];

            if row.chunks_exact(4).any(|pixel| pixel.last() != Some(&255)) {
                return false;
            }
        }

        true
    }
}

/// Track changes in the grid to add or to remove graphics.
#[derive(Debug, Default)]
pub struct Graphics {
    /// Last generated identifier.
    pub last_id: u64,

    queue: Arc<Mutex<TextureQueue>>,

    /// Shared palette for Sixel graphics.
    pub sixel_shared_palette: Option<Vec<Rgb>>,

    /// Cell height in pixels.
    pub cell_height: f32,

    /// Cell width in pixels.
    pub cell_width: f32,

    /// Current Sixel parser.
    pub sixel_parser: Option<Box<sixel::Parser>>,
}

impl Graphics {
    /// Create a new instance, and initialize it with the dimensions of the
    /// window.
    pub fn new<S: Dimensions>(size: &S) -> Self {
        let mut graphics = Graphics::default();
        graphics.resize(size);
        graphics
    }

    /// Generate a new graphic identifier.
    pub fn next_id(&mut self) -> GraphicId {
        self.last_id += 1;
        GraphicId(self.last_id)
    }

    pub(crate) fn has_images(&self) -> bool {
        self.last_id != 0 && self.queue.lock().has_images()
    }

    /// Get queues to update graphics in the grid.
    ///
    /// If all queues are empty, it returns `None`.
    pub fn take_queues(&mut self) -> Option<UpdateQueues> {
        self.queue.lock().take()
    }

    /// Update cell dimensions.
    pub fn resize<S: Dimensions>(&mut self, size: &S) {
        self.cell_height = size.cell_height();
        self.cell_width = size.cell_width();
    }

    pub fn graphics_attribute<L: EventListener>(&self, event_proxy: &L, pi: u16, pa: u16) {
        // From Xterm documentation:
        //
        //   CSI ? Pi ; Pa ; Pv S
        //
        //   Pi = 1  -> item is number of color registers.
        //   Pi = 2  -> item is Sixel graphics geometry (in pixels).
        //   Pi = 3  -> item is ReGIS graphics geometry (in pixels).
        //
        //   Pa = 1  -> read attribute.
        //   Pa = 2  -> reset to default.
        //   Pa = 3  -> set to value in Pv.
        //   Pa = 4  -> read the maximum allowed value.
        //
        //   Pv is ignored by xterm except when setting (Pa == 3).
        //   Pv = n <- A single integer is used for color registers.
        //   Pv = width ; height <- Two integers for graphics geometry.
        //
        //   xterm replies with a control sequence of the same form:
        //
        //   CSI ? Pi ; Ps ; Pv S
        //
        //   where Ps is the status:
        //   Ps = 0  <- success.
        //   Ps = 1  <- error in Pi.
        //   Ps = 2  <- error in Pa.
        //   Ps = 3  <- failure.
        //
        //   On success, Pv represents the value read or set.

        fn generate_response(pi: u16, ps: u16, pv: &[usize]) -> String {
            let mut text = format!("\x1b[?{pi};{ps}");
            for item in pv {
                let _ = write!(&mut text, ";{item}");
            }
            text.push('S');
            text
        }

        let (ps, pv) = match pi {
            1 => {
                match pa {
                    1 => (0, &[sixel::MAX_COLOR_REGISTERS][..]), // current value is always the
                    // maximum
                    2 => (3, &[][..]), // Report unsupported
                    3 => (3, &[][..]), // Report unsupported
                    4 => (0, &[sixel::MAX_COLOR_REGISTERS][..]),
                    _ => (2, &[][..]), // Report error in Pa
                }
            },

            2 => {
                match pa {
                    1 => {
                        event_proxy.send_event(Event::TextAreaSizeRequest(Arc::new(
                            move |window_size| {
                                let width = window_size.num_cols * window_size.cell_width;
                                let height = window_size.num_lines * window_size.cell_height;
                                let graphic_dimensions = [
                                    cmp::min(width as usize, MAX_GRAPHIC_DIMENSIONS[0]),
                                    cmp::min(height as usize, MAX_GRAPHIC_DIMENSIONS[1]),
                                ];

                                let (ps, pv) = (0, &graphic_dimensions[..]);
                                generate_response(pi, ps, pv)
                            },
                        )));
                        return;
                    },
                    2 => (3, &[][..]), // Report unsupported
                    3 => (3, &[][..]), // Report unsupported
                    4 => (0, &MAX_GRAPHIC_DIMENSIONS[..]),
                    _ => (2, &[][..]), // Report error in Pa
                }
            },

            3 => {
                (1, &[][..]) // Report error in Pi (ReGIS unknown)
            },

            _ => {
                (1, &[][..]) // Report error in Pi
            },
        };

        event_proxy.send_event(Event::PtyWrite(generate_response(pi, ps, pv)));
    }

    pub fn start_sixel_graphic(&mut self, params: &Params) {
        let palette = self.sixel_shared_palette.take();
        self.sixel_parser = Some(Box::new(sixel::Parser::new(params, palette)));
    }
}

pub fn parse_sixel<L: EventListener>(term: &mut Term<L>, parser: sixel::Parser) {
    match parser.finish() {
        Ok((graphic, palette)) => insert_graphic(term, graphic, Some(palette)),
        Err(err) => log::warn!("Failed to parse Sixel data: {err}"),
    }
}

pub fn insert_graphic<L: EventListener>(
    term: &mut Term<L>,
    graphic: GraphicData,
    palette: Option<Vec<Rgb>>,
) {
    let cell_width = term.graphics.cell_width as usize;
    let cell_height = term.graphics.cell_height as usize;

    // Store last palette if we receive a new one, and it is shared.
    if let Some(palette) = palette {
        if !term.mode().contains(TermMode::SIXEL_PRIV_PALETTE) {
            term.graphics.sixel_shared_palette = Some(palette);
        }
    }

    if graphic.width > MAX_GRAPHIC_DIMENSIONS[0] || graphic.height > MAX_GRAPHIC_DIMENSIONS[1] {
        return;
    }

    let width = graphic.width as u16;
    let height = graphic.height as u16;

    if width == 0 || height == 0 {
        return;
    }

    let graphic_id = term.graphics.next_id();

    // If SIXEL_DISPLAY is disabled, the start of the graphic is the
    // cursor position, and the grid can be scrolled if the graphic is
    // larger than the screen. The cursor is moved to the next line
    // after the graphic.
    //
    // If it is disabled, the graphic starts at (0, 0), the grid is never
    // scrolled, and the cursor position is unmodified.

    let scrolling = !term.mode().contains(TermMode::SIXEL_DISPLAY);

    let leftmost = if scrolling { term.grid().cursor.point.column.0 } else { 0 };

    // A very simple optimization is to detect is a new graphic is replacing
    // completely a previous one. This happens if the following conditions
    // are met:
    //
    // - Both graphics are attached to the same top-left cell.
    // - Both graphics have the same size.
    // - The new graphic does not contain transparent pixels.
    //
    // In this case, we will ignore cells with a reference to the replaced
    // graphic.

    let skip_textures = {
        if graphic.maybe_transparent() {
            HashSet::new()
        } else {
            let mut set = HashSet::new();

            let line = if scrolling { term.grid().cursor.point.line } else { Line(0) };

            if let Some(old_graphics) = term.grid()[line][Column(leftmost)].graphics() {
                for graphic in old_graphics {
                    let tex = &*graphic.texture;
                    if tex.width == width && tex.height == height && tex.cell_height == cell_height
                    {
                        set.insert(tex.id);
                    }
                }
            }

            set
        }
    };

    // Fill the cells under the graphic.
    //
    // The cell in the first column contains a reference to the
    // graphic, with the offset from the start. The rest of the
    // cells are not overwritten, allowing any text behind
    // transparent portions of the image to be visible.

    let texture = Arc::new(TextureRef {
        id: graphic_id,
        width,
        height,
        cell_height,
        queue: Arc::downgrade(&term.graphics.queue),
    });

    for (top, offset_y) in (0..).zip((0..height).step_by(cell_height)) {
        let line = if scrolling {
            term.grid().cursor.point.line
        } else {
            // Check if the image is beyond the screen limit.
            if top >= term.screen_lines() as i32 {
                break;
            }

            Line(top)
        };

        // Store a reference to the graphic in the first column.
        let row_len = term.grid()[line].len();
        for (left, offset_x) in (leftmost..).zip((0..width).step_by(cell_width)) {
            if left >= row_len {
                break;
            }

            let graphic_cell = GraphicCell { texture: texture.clone(), offset_x, offset_y };

            let mut cell = term.grid().cursor.template.clone();
            let cell_ref = &mut term.grid_mut()[line][Column(left)];

            // If the cell contains any graphics, and the region of the cell
            // is not fully filled by the new graphic, the old graphics are
            // kept in the cell.
            let graphics = match cell_ref.take_graphics() {
                Some(mut old_graphics)
                    if old_graphics
                        .iter()
                        .any(|graphic| !skip_textures.contains(&graphic.texture.id))
                        && !graphic.is_filled(
                            offset_x as usize,
                            offset_y as usize,
                            cell_width,
                            cell_height,
                        ) =>
                {
                    // Ensure that we don't exceed the graphics limit per cell.
                    while old_graphics.len() >= MAX_GRAPHICS_PER_CELL {
                        drop(old_graphics.remove(0));
                    }

                    old_graphics.push(graphic_cell);
                    old_graphics
                },

                _ => smallvec::smallvec![graphic_cell],
            };

            cell.set_graphics(graphics);
            *cell_ref = cell;
        }

        term.mark_line_damaged(line);

        if scrolling && offset_y < height.saturating_sub(cell_height as u16) {
            term.linefeed();
        }
    }

    if term.mode().contains(TermMode::SIXEL_CURSOR_TO_THE_RIGHT) {
        let graphic_columns = graphic.width.div_ceil(cell_width);
        term.move_forward(graphic_columns);
    } else if scrolling {
        term.linefeed();
        term.carriage_return();
    }

    // Add the graphic data to the pending queue.
    term.graphics.queue.lock().insert(GraphicData { id: graphic_id, ..graphic });
}

#[test]
fn check_opaque_region() {
    let graphic = GraphicData {
        id: GraphicId(0),
        width: 10,
        height: 10,
        color_type: ColorType::Rgb,
        pixels: vec![255; 10 * 10 * 3],
        is_opaque: true,
    };

    assert!(graphic.is_filled(1, 1, 3, 3));
    assert!(!graphic.is_filled(8, 8, 10, 10));

    let pixels = {
        // Put a transparent 3x3 box inside the picture.
        let mut data = vec![255; 10 * 10 * 4];
        for y in 3..6 {
            let offset = y * 10 * 4;
            data[offset..offset + 3 * 4].fill(0);
        }
        data
    };

    let graphic = GraphicData {
        id: GraphicId(0),
        pixels,
        width: 10,
        height: 10,
        color_type: ColorType::Rgba,
        is_opaque: false,
    };

    assert!(graphic.is_filled(0, 0, 3, 3));
    assert!(!graphic.is_filled(1, 1, 4, 4));
}
