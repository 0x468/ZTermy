use std::{env, fs, path::Path, process::Command};

fn git_revision() -> Option<String> {
    if !Path::new(".git").exists() {
        return None;
    }
    let output = Command::new("git")
        .args([
            "rev-parse",
            "--git-path",
            "HEAD",
            "--git-common-dir",
            "--short=9",
            "HEAD",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let mut lines = str::from_utf8(&output.stdout).ok()?.lines();
    let head = lines.next()?;
    let common = Path::new(lines.next()?);
    println!("cargo::rerun-if-changed={head}");
    // A linked worktree has its own HEAD but shares branch refs with the main checkout.
    if let Some(branch) = fs::read_to_string(head).ok()?.trim().strip_prefix("ref: ") {
        let path = common.join(branch);
        if path.exists() {
            println!("cargo::rerun-if-changed={}", path.display());
        } else {
            println!(
                "cargo::rerun-if-changed={}",
                common.join("packed-refs").display()
            );
            println!(
                "cargo::rerun-if-changed={}",
                common.join("refs/heads").display()
            );
        }
    }
    Some(lines.next()?.to_owned())
}

fn main() {
    const RESOURCE: &str = "packaging/windows/ztermy.rc";
    println!("cargo::rerun-if-changed={RESOURCE}");
    println!("cargo::rerun-if-changed=resources/branding/ztermy.ico");
    println!("cargo::rerun-if-changed=packaging/windows/ztermy.manifest");
    println!("cargo::rustc-link-arg-bin=ztermy=/Brepro");
    if let Some(revision) = git_revision() {
        println!("cargo::rustc-env=ZTERMY_REVISION={revision}");
    }
    for key in ["TARGET", "PROFILE"] {
        println!("cargo::rustc-env=ZTERMY_{key}={}", env::var(key).unwrap());
    }
    let rustc = Command::new(env::var_os("RUSTC").unwrap())
        .arg("-V")
        .output()
        .expect("query Rust compiler version");
    let version = str::from_utf8(&rustc.stdout).unwrap();
    println!("cargo::rustc-env=ZTERMY_RUSTC={}", version.trim());

    let version = [
        concat!(
            "ZTERMY_VERSION_NUM=",
            env!("CARGO_PKG_VERSION_MAJOR"),
            ",",
            env!("CARGO_PKG_VERSION_MINOR"),
            ",",
            env!("CARGO_PKG_VERSION_PATCH"),
            ",0"
        ),
        concat!("ZTERMY_VERSION_TEXT=\"", env!("CARGO_PKG_VERSION"), "\""),
    ];
    embed_resource::compile_for(RESOURCE, ["ztermy"], version)
        .manifest_required()
        .expect("compile Windows application resources");
}
