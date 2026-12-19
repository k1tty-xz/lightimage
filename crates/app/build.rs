//! Embeds the manifest (DPI awareness, UTF-8 code page, long paths), the icon and the
//! version info into the program file, and into the tests, which create its window.

fn main() {
    println!("cargo:rerun-if-changed=resources/app.rc");
    println!("cargo:rerun-if-changed=resources/app.manifest");
    println!("cargo:rerun-if-changed=resources/lightimage.ico");
    // The fixed numeric part of VERSIONINFO (0,1,0,0), free of any pre-release suffix.
    let version = env!("CARGO_PKG_VERSION");
    let numeric = format!(
        "{},{},{}",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    embed_resource::compile_for_everything(
        "resources/app.rc",
        [
            format!("VERSION_STR=\"{version}\""),
            format!("VERSION_NUM={numeric},0"),
        ],
    )
    .manifest_required()
    .unwrap();
}
