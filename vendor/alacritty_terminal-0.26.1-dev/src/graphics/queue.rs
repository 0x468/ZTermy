//! ztermy Sixel texture lifetime tracking for the cell-based renderer.

use std::collections::BTreeMap;
use std::mem;

use super::{GraphicData, GraphicId};

/// Queues to add or to remove the textures in the display.
#[derive(Debug, Default)]
pub struct UpdateQueues {
    pub pending: BTreeMap<GraphicId, GraphicData>,
    pub remove_queue: Vec<GraphicId>,
}

const PIXEL_BUDGET: usize = 64 * 1024 * 1024;

/// Count a frame once, from insertion until its last cell vanishes or it
/// ages out. A presentation transfers its pixels without resetting its age.
#[derive(Debug, Default)]
pub(super) struct TextureQueue {
    sizes: BTreeMap<GraphicId, usize>,
    bytes: usize,
    updates: UpdateQueues,
}

impl TextureQueue {
    pub(super) fn has_images(&self) -> bool {
        !self.sizes.is_empty()
    }

    pub(super) fn insert(&mut self, graphic: GraphicData) {
        let size = graphic.pixels.len();
        self.sizes.insert(graphic.id, size);
        self.bytes += size;
        self.updates.pending.insert(graphic.id, graphic);

        while self.bytes > PIXEL_BUDGET {
            let (&oldest, _) = self.sizes.first_key_value().unwrap();
            self.remove(oldest);
        }
    }

    pub(super) fn remove(&mut self, id: GraphicId) {
        // Evicted textures can still have references in scrollback.
        if let Some(size) = self.sizes.remove(&id) {
            self.bytes -= size;
            if self.updates.pending.remove(&id).is_none() {
                self.updates.remove_queue.push(id);
            }
        }
    }

    pub(super) fn take(&mut self) -> Option<UpdateQueues> {
        if self.updates.pending.is_empty() && self.updates.remove_queue.is_empty() {
            return None;
        }

        Some(mem::take(&mut self.updates))
    }
}

#[test]
fn oldest_frame_is_retired_across_presentation_boundaries() {
    use super::ColorType;

    let frame = |id, height| GraphicData {
        id: GraphicId(id),
        width: 4096,
        height,
        color_type: ColorType::Rgba,
        pixels: vec![0; 4096 * height * 4],
        is_opaque: false,
    };
    let mut queue = TextureQueue::default();
    queue.insert(frame(1, 2048));
    drop(queue.take());
    queue.insert(frame(2, 2048));
    assert_eq!(queue.bytes, PIXEL_BUDGET);
    queue.insert(frame(3, 1));
    let updates = queue.take().unwrap();
    assert_eq!(updates.remove_queue, [GraphicId(1)]);
    assert_eq!(updates.pending.len(), 2);
    drop(updates);

    // The evicted frame's last grid cell disappears after its texture.
    queue.remove(GraphicId(1));
    queue.remove(GraphicId(2));
    queue.remove(GraphicId(3));
    assert_eq!(queue.take().unwrap().remove_queue, [GraphicId(2), GraphicId(3)]);
    assert_eq!(queue.bytes, 0);
}
