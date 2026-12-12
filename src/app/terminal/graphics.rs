use std::{collections::BTreeMap, sync::Arc};

use alacritty_terminal::{
    graphics::{GraphicData, GraphicId},
    grid::Dimensions,
};
use gpui_kit::*;
use image::{Frame, RgbaImage};
use ztermy::terminal::Screen;

use super::paint::Geometry;

const PIXEL_BUDGET: usize = 64 * 1024 * 1024;

struct Raster {
    image: Arc<RenderImage>,
    width: u32,
    height: u32,
    cell_width: u16,
    cell_height: u16,
}

impl Raster {
    fn from_graphic(data: GraphicData, (cell_width, cell_height): (u16, u16)) -> Self {
        let width = data.width as u32;
        let height = data.height as u32;
        let mut bgra = data.pixels;
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let pixels =
            RgbaImage::from_raw(width, height, bgra).expect("Sixel decoder produces RGBA pixels");
        Self {
            image: Arc::new(RenderImage::new([Frame::new(pixels)])),
            width,
            height,
            cell_width,
            cell_height,
        }
    }

    fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

#[derive(Default)]
pub(super) struct Graphics {
    frames: BTreeMap<GraphicId, Raster>,
    bytes: usize,
}

impl Graphics {
    pub fn update(&mut self, screen: &mut Screen, cx: &mut App) {
        let mut changes = screen.term.graphics_take_queues();
        if self.frames.is_empty() && changes.is_none() {
            return;
        }
        if screen.term.grid().history_size() == 0 {
            // Spare scrollback rows can retain an erased picture after ED 3.
            screen.term.grid_mut().truncate();
            if let Some(expired) = screen.term.graphics_take_queues() {
                changes
                    .get_or_insert_with(Default::default)
                    .remove_queue
                    .extend(expired.remove_queue);
            }
        }
        let Some(mut changes) = changes else { return };
        changes.remove_queue.sort_unstable();
        for id in &changes.remove_queue {
            if let Some(raster) = self.frames.remove(id) {
                self.bytes -= raster.bytes();
                cx.drop_image(raster.image, None);
            }
        }
        for data in changes.pending {
            let id = data.id;
            if changes.remove_queue.binary_search(&id).is_ok() {
                continue;
            }
            let raster = Raster::from_graphic(data, screen.graphic_cell_pixels());
            self.bytes += raster.bytes();
            self.frames.insert(id, raster);
            while self.bytes > PIXEL_BUDGET {
                let (_, oldest) = self.frames.pop_first().expect("resident raster");
                self.bytes -= oldest.bytes();
                cx.drop_image(oldest.image, None);
            }
        }
    }

    // Changing windows retires the source atlas tiles. The new atlas can
    // upload visible images from the same decoded frames on its first paint.
    pub fn drop_tiles(&self, cx: &mut App) {
        for raster in self.frames.values() {
            cx.drop_image(raster.image.clone(), None);
        }
    }

    pub fn paint(&self, screen: &Screen, geometry: Geometry, window: &mut Window) {
        if self.frames.is_empty() {
            return;
        }
        let grid = screen.term.grid();
        let mut visible: BTreeMap<GraphicId, Vec<Strip>> = BTreeMap::new();
        for cell in grid.display_iter() {
            let Some(tiles) = cell.graphics() else {
                continue;
            };
            let column = cell.point.column.0;
            let row = cell.point.line.0 + grid.display_offset() as i32;
            for tile in tiles {
                let id = tile.graphic_id();
                let Some(raster) = self.frames.get(&id) else {
                    continue;
                };
                let strips = visible.entry(id).or_default();
                if let Some(last) = strips.last_mut()
                    && last.row == row
                    && last.end == column
                    && last.y == tile.offset_y
                    && usize::from(last.x)
                        + (last.end - last.start) * usize::from(raster.cell_width)
                        == usize::from(tile.offset_x)
                {
                    last.end += 1;
                } else {
                    strips.push(Strip {
                        row,
                        start: column,
                        end: column + 1,
                        x: tile.offset_x,
                        y: tile.offset_y,
                    });
                }
            }
        }
        for (id, strips) in visible {
            let raster = &self.frames[&id];
            let sx = geometry.width / f32::from(raster.cell_width);
            let sy = geometry.height / f32::from(raster.cell_height);
            let image_size = size(sx * raster.width as f32, sy * raster.height as f32);
            for strip in strips {
                let origin = geometry.position(strip.start, strip.row);
                let clip = Bounds::new(
                    origin,
                    size(
                        geometry.width * (strip.end - strip.start) as f32,
                        geometry.height,
                    ),
                );
                let image = Bounds::new(
                    origin - point(sx * f32::from(strip.x), sy * f32::from(strip.y)),
                    image_size,
                );
                let _ = window.paint_image(
                    clip.intersect(&geometry.area),
                    image,
                    Corners::default(),
                    raster.image.clone(),
                    0,
                    false,
                );
            }
        }
    }
}

// Only live grid cells contribute a strip. Erased cells and scrolled-off pixels never draw.
struct Strip {
    row: i32,
    start: usize,
    end: usize,
    x: u16,
    y: u16,
}

#[cfg(test)]
mod tests {
    use super::{Graphics, Screen};
    use alacritty_terminal::index::{Column, Line};
    use gpui_kit::TestAppContext;
    use ztermy::terminal::GridSize;

    #[gpui_kit::test]
    fn sixel_survives_fragmented_output_and_releases_pixels_when_history_is_cleared(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let mut screen = Screen::new(GridSize::new(10, 5).with_cell_pixels(4, 6));
            let mut graphics = Graphics::default();
            let mut replies = String::new();
            screen.feed(b"\x1b[c\x1b[?2;1;0S", |s| replies.push_str(&s));
            assert_eq!(replies, "\x1b[?62;4;6;22c\x1b[?2;0;40;30S");
            // Changing DPI can leave the number of rows and columns unchanged.
            screen.resize(GridSize::new(10, 5).with_cell_pixels(6, 9));
            replies.clear();
            screen.feed(b"\x1b[?2;1;0S", |s| replies.push_str(&s));
            assert_eq!(replies, "\x1b[?2;0;60;45S");
            let frame = b"\x1b[2;2H\x1bP9;1q\"1;1;12;12#1;2;100;40;0!12~-!12~\x1b\\";
            for part in frame.chunks(3) {
                screen.feed(part, |_| {});
                graphics.update(&mut screen, cx);
            }
            let id = screen.term.grid()[Line(1)][Column(1)].graphics().unwrap()[0].graphic_id();
            let raster = &graphics.frames[&id];
            assert_eq!((raster.width, raster.height), (12, 12));
            assert_eq!((raster.cell_width, raster.cell_height), (4, 6));
            assert_eq!(&raster.image.as_bytes(0).unwrap()[..4], &[0, 102, 255, 255]);
            screen.feed(b"\x1b[?1049h\x1b[2J", |_| {});
            graphics.update(&mut screen, cx);
            assert!(screen.term.grid()[Line(1)][Column(1)].graphics().is_none());
            assert_eq!(graphics.bytes, 12 * 12 * 4);
            screen.feed(b"\x1b[?1049l\x1b[2J\x1b[3J", |_| {});
            graphics.update(&mut screen, cx);
            assert!(graphics.frames.is_empty());
            assert_eq!(graphics.bytes, 0);
        });
    }
}
