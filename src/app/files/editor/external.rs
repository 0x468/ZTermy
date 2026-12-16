use std::{
    env, fs,
    io::{self, Read},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::sync::Notify;
use ztermy::ssh::edit::LIMIT;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::app) enum Program {
    Notepad,
    Code,
    Custom,
}

impl Program {
    pub(in crate::app) fn label(self) -> &'static str {
        match self {
            Self::Notepad => "记事本",
            Self::Code => "VS Code",
            Self::Custom => "自定义",
        }
    }

    fn resolve(self, custom: Option<PathBuf>) -> Result<PathBuf> {
        match self {
            Program::Custom => custom.filter(|path| {
                path.is_absolute()
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                    && path.is_file()
            }),
            _ => self.executable(),
        }
        .with_context(|| format!("找不到{}编辑器", self.label()))
    }

    pub(super) fn available(self) -> bool {
        self.executable().is_some()
    }

    fn executable(self) -> Option<PathBuf> {
        if self == Self::Custom {
            return None;
        }
        if self == Self::Notepad {
            let exe = PathBuf::from(env::var_os("SystemRoot")?).join(r"System32\notepad.exe");
            return (exe.is_absolute() && exe.is_file()).then_some(exe);
        }
        let installations = [
            ("LOCALAPPDATA", r"Programs\Microsoft VS Code"),
            ("ProgramFiles", "Microsoft VS Code"),
            ("ProgramFiles(x86)", "Microsoft VS Code"),
        ];
        for (key, relative) in installations {
            if let Some(root) = env::var_os(key) {
                let exe = PathBuf::from(root).join(relative).join("Code.exe");
                if exe.is_absolute() && exe.is_file() {
                    return Some(exe);
                }
            }
        }
        // VS Code normally adds its bin directory to PATH. Launch Code.exe directly.
        for dir in env::split_paths(&env::var_os("PATH")?).filter(|p| p.is_absolute()) {
            let exe = dir.join("Code.exe");
            if exe.is_file() {
                return Some(exe);
            }
            if dir.join("code.cmd").is_file()
                && let Some(root) = dir.parent()
                && root.join("Code.exe").is_file()
            {
                return Some(root.join("Code.exe"));
            }
        }
        None
    }
}

pub(super) struct CopyFile {
    recheck: Arc<Notify>,
    path: PathBuf,
    program: Program,
    executable: PathBuf,
    original: [u8; 32],
}

impl CopyFile {
    pub(super) fn open(
        program: Program,
        custom: Option<PathBuf>,
        name: &str,
        bytes: &[u8],
    ) -> Result<Self> {
        let executable = program.resolve(custom)?;
        let (directory, copy) = Self::prepare(program, executable, name, bytes)?;
        copy.reopen(None)?;
        // An editor can keep the document open even after its launcher exits.
        // Only an explicit, verified discard may remove the user's copy.
        let _ = directory.keep();
        Ok(copy)
    }

    fn prepare(
        program: Program,
        executable: PathBuf,
        name: &str,
        bytes: &[u8],
    ) -> Result<(TempDir, Self)> {
        let directory = tempfile::Builder::new()
            .prefix("ztermy-")
            .tempdir()
            .context("无法创建本机临时目录")?;
        let mut path = directory.path().join(name);
        // A .code-workspace argument opens the described workspace instead of its JSON.
        if name.to_ascii_lowercase().ends_with(".code-workspace") {
            path.as_mut_os_string().push(".txt");
        }
        fs::write(&path, bytes).context("无法创建本机副本")?;
        Ok((
            directory,
            Self {
                recheck: Arc::default(),
                path,
                program,
                executable,
                original: Sha256::digest(bytes).into(),
            },
        ))
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn reopen(&self, other: Option<(Program, Option<PathBuf>)>) -> Result<()> {
        let chosen;
        let (program, executable) = if let Some((program, custom)) = other {
            chosen = program.resolve(custom)?;
            (program, &chosen)
        } else {
            (self.program, &self.executable)
        };
        let mut command = Command::new(executable);
        if program == Program::Code
            || executable
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("Code.exe"))
        {
            command
                .env_remove("ELECTRON_RUN_AS_NODE")
                .arg("--new-window");
        }
        command
            .arg(&self.path)
            .spawn()
            .with_context(|| format!("无法启动{}", program.label()))?;
        Ok(())
    }

    pub(super) fn watcher(&self) -> Watcher {
        Watcher {
            recheck: self.recheck.clone(),
            path: self.path.clone(),
            digest: self.original,
            seen: None,
            error: None,
            rechecking: false,
        }
    }

    pub(super) fn read(&self) -> Result<Vec<u8>> {
        let meta = fs::symlink_metadata(&self.path).context("无法访问本机副本")?;
        read_copy(&self.path, &meta)
    }

    pub(super) fn verified(&self, expected: &[u8]) -> Result<Vec<u8>> {
        // File locks and same-size saves need not change the modification time.
        self.read()
            .and_then(|bytes| {
                ensure!(bytes == expected, "本机副本已变化，请重新核对");
                Ok(bytes)
            })
            .inspect_err(|_| self.recheck.notify_one())
    }

    // Check for file locks while the editor can still let the user retry.
    pub(super) fn cleanup(&self, expected: &[u8]) -> Result<()> {
        self.verified(expected)?;
        match fs::remove_file(&self.path) {
            Ok(()) => {
                let _ = fs::remove_dir(self.path.parent().unwrap());
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error).context("无法删除本机副本，请关闭外部编辑器后重试"),
        }
    }
}

fn read_copy(path: &Path, meta: &fs::Metadata) -> Result<Vec<u8>> {
    ensure!(meta.is_file(), "本机副本不是普通文件");
    ensure!(meta.len() <= LIMIT as u64, "本机副本超过 1 MiB");
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)
        .and_then(|file| file.take(LIMIT as u64 + 1).read_to_end(&mut bytes))
        .context("无法读取本机副本，请关闭占用它的程序")?;
    ensure!(bytes.len() <= LIMIT, "本机副本超过 1 MiB");
    Ok(bytes)
}

#[derive(Clone, Copy, PartialEq)]
struct Stamp {
    created: u64,
    written: u64,
    size: u64,
}

impl From<&fs::Metadata> for Stamp {
    fn from(meta: &fs::Metadata) -> Self {
        Self {
            created: meta.creation_time(),
            written: meta.last_write_time(),
            size: meta.len(),
        }
    }
}

pub(super) struct Watcher {
    recheck: Arc<Notify>,
    path: PathBuf,
    digest: [u8; 32],
    seen: Option<Stamp>,
    error: Option<String>,
    rechecking: bool,
}

impl Watcher {
    pub(super) async fn changed(&mut self) -> Result<Vec<u8>> {
        loop {
            tokio::select! {
                _ = self.recheck.notified() => {
                    self.seen = None;
                    self.rechecking = true;
                },
                _ = tokio::time::sleep(Duration::from_millis(450)) => {}
            }
            // Observe the path, not an open file handle. Editors may replace the file on save.
            let meta = tokio::fs::symlink_metadata(&self.path).await;
            let stamp = meta.as_ref().ok().map(Stamp::from);
            if stamp.is_some() && stamp == self.seen && self.error.is_none() {
                continue;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
            let path = self.path.clone();
            let result = tokio::task::spawn_blocking(move || {
                let meta = fs::symlink_metadata(&path).context("无法访问本机副本")?;
                if Some(Stamp::from(&meta)) != stamp {
                    return Ok(None);
                }
                let bytes = read_copy(&path, &meta)?;
                let after = fs::symlink_metadata(&path).context("无法访问本机副本")?;
                Ok::<_, anyhow::Error>((Some(Stamp::from(&after)) == stamp).then_some(bytes))
            })
            .await?;
            match result {
                Ok(Some(bytes)) => {
                    let recovered = self.error.take().is_some() || self.rechecking;
                    self.rechecking = false;
                    self.seen = stamp;
                    let hash: [u8; 32] = Sha256::digest(&bytes).into();
                    if recovered || hash != self.digest {
                        self.digest = hash;
                        return Ok(bytes);
                    }
                }
                Ok(None) => continue,
                Err(error) => {
                    let message = error.to_string();
                    if self.error.as_ref() != Some(&message) {
                        self.error = Some(message);
                        return Err(error);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use tokio::time::timeout;

    #[tokio::test]
    async fn coalesces_saves_and_follows_replacement_even_after_an_oversized_edit() {
        let (_directory, copy) = CopyFile::prepare(
            Program::Code,
            PathBuf::new(),
            "远端.code-workspace",
            b"base",
        )
        .unwrap();
        assert_eq!(copy.path().extension().unwrap(), "txt");
        let mut watcher = copy.watcher();
        let next = async |watch: &mut Watcher| {
            timeout(Duration::from_secs(5), watch.changed())
                .await
                .unwrap()
        };
        fs::write(copy.path(), b"editing").unwrap();
        assert_eq!(next(&mut watcher).await.unwrap(), b"editing");
        fs::write(copy.path(), vec![0; LIMIT + 1]).unwrap();
        assert!(
            next(&mut watcher)
                .await
                .unwrap_err()
                .to_string()
                .contains("1 MiB")
        );

        let replacement = copy.path().with_extension("tmp");
        fs::write(&replacement, b"final").unwrap();
        fs::rename(replacement, copy.path()).unwrap();
        assert_eq!(next(&mut watcher).await.unwrap(), b"final");
        fs::write(copy.path(), b"final").unwrap();
        assert!(
            timeout(Duration::from_millis(950), watcher.changed())
                .await
                .is_err()
        );
    }

    #[test]
    fn locked_copy_stays_available_until_cleanup_is_retried() {
        let (_directory, copy) =
            CopyFile::prepare(Program::Notepad, PathBuf::new(), "草稿.txt", b"base").unwrap();
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(copy.path())
            .unwrap();
        assert!(copy.cleanup(b"base").is_err());
        drop(locked);
        assert_eq!(copy.read().unwrap(), b"base");
        copy.cleanup(b"base").unwrap();
        assert!(!copy.path().exists());
    }

    #[tokio::test]
    async fn rejected_discard_refreshes_a_save_with_unchanged_metadata() {
        let (_directory, copy) =
            CopyFile::prepare(Program::Notepad, PathBuf::new(), "a.txt", b"base").unwrap();
        let mut watcher = copy.watcher();
        fs::write(copy.path(), [0, 1]).unwrap();
        let first = timeout(Duration::from_secs(4), watcher.changed())
            .await
            .unwrap()
            .unwrap();
        let stamp = fs::metadata(copy.path()).unwrap().modified().unwrap();
        fs::write(copy.path(), [0, 2]).unwrap();
        fs::File::options()
            .write(true)
            .open(copy.path())
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        assert!(copy.cleanup(&first).is_err());
        let next = timeout(Duration::from_secs(4), watcher.changed())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(next, [0, 2]);
        copy.cleanup(&next).unwrap();
    }
}
