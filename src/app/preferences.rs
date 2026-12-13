use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

use gpui_kit::{App, Task};
use serde::{Serialize, de::DeserializeOwned};

// Keep the entire write chain off the foreground executor. During shutdown
// Windows may stop dispatching UI work before the last save starts.
pub(super) fn enqueue(
    previous: Option<Task<()>>,
    save: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
    on_error: impl FnOnce(&mut App) + 'static,
    cx: &mut App,
) -> Task<()> {
    let (failed, result) = tokio::sync::oneshot::channel();
    let pending = cx.background_executor().spawn(async move {
        if let Some(previous) = previous {
            previous.await;
        }
        if save().is_err() {
            let _ = failed.send(());
        }
    });
    cx.spawn(async move |cx| {
        if result.await.is_ok() {
            cx.update(on_error);
        }
    })
    .detach();
    pending
}

pub(super) fn read<T: Default + DeserializeOwned>(
    directory: &Path,
    name: &str,
) -> anyhow::Result<T> {
    match fs::read(directory.join(name)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(T::default()),
        bytes => Ok(serde_json::from_slice(&bytes?)?),
    }
}

pub(super) fn write(directory: &Path, name: &str, value: &impl Serialize) -> anyhow::Result<()> {
    fs::create_dir_all(directory)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(&serde_json::to_vec(value)?)?;
    file.persist(directory.join(name))?;
    Ok(())
}
