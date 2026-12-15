use super::{HashMap, Layout, Sink, mux::WindowInfo};
use std::sync::{Arc, Mutex};

// When a sibling disappears locally, the surviving PTY asks for more columns
// or rows. Preserve the proportions from before that temporary enlargement.
// Only the resize path and manager snapshots touch this map, never PTY output.
#[derive(Default, Clone)]
pub(in crate::app) struct Proportions(Arc<Mutex<HashMap<u32, Layout>>>);

impl Proportions {
    pub(super) fn before_resize(&self, window: u32, layout: &Layout, panes: &HashMap<u32, Sink>) {
        let ids = layout.panes();
        let mut saved = self.0.lock().unwrap();
        if ids
            .iter()
            .any(|id| panes.get(id).is_some_and(Sink::is_closed))
        {
            if saved.get(&window).is_none_or(|old| old.panes() != ids) {
                saved.insert(window, layout.clone());
            }
        } else {
            saved.remove(&window);
        }
    }

    pub(super) fn forget(&self, window: u32) {
        self.0.lock().unwrap().remove(&window);
    }

    pub fn apply(&self, views: &mut [WindowInfo]) {
        let saved = self.0.lock().unwrap();
        for view in views {
            if let Some(initial) = saved.get(&view.id)
                && initial.panes() == view.layout.panes()
            {
                view.layout = initial.clone();
            }
        }
    }
}
