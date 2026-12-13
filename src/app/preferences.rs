use std::{
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

use serde::{Serialize, de::DeserializeOwned};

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
