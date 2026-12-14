fn main() {
    const RESOURCE: &str = "packaging/windows/ztermy.rc";
    println!("cargo::rerun-if-changed={RESOURCE}");
    println!("cargo::rerun-if-changed=resources/branding/ztermy.ico");
    println!("cargo::rerun-if-changed=packaging/windows/ztermy.manifest");
    println!("cargo::rustc-link-arg-bin=ztermy=/Brepro");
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
