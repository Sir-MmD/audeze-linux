use std::{collections::HashMap, env, path::PathBuf};

fn main() {
    // The app's artwork and fonts. `assets/vendor` is a private set that is never
    // committed; AUDEZE_ART=free builds without it even if it is there.
    let assets = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../assets");
    println!("cargo::rerun-if-env-changed=AUDEZE_ART");
    println!("cargo::rerun-if-changed={}", assets.display());
    let vendor = assets.join("vendor");
    let free = env::var("AUDEZE_ART").is_ok_and(|art| art == "free");
    let art = if !free && vendor.join("set.slint").exists() {
        vendor
    } else {
        assets.join("free")
    };

    let icon = art.join("icon.png");
    println!("cargo::rustc-env=AUDEZE_ICON={}", icon.display());

    // The tests find controls by their labels, which needs Slint's debug info.
    let debug = env::var("PROFILE").is_ok_and(|profile| profile == "debug");
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths(HashMap::from([("art".into(), art)]))
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles)
        .with_debug_info(debug)
        .with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("the interface compiles");
}
