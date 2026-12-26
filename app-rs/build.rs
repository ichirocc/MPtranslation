//! Embeds the Windows application manifest: common controls v6 (visual
//! styles), per-monitor DPI awareness v2, UTF-8 code page, Windows 10/11; and the icon (app.rc).
fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        use embed_manifest::manifest::{ActiveCodePage, DpiAwareness, Setting, SupportedOS};
        use embed_manifest::{embed_manifest, new_manifest};
        embed_manifest(
            new_manifest("MagiTranslator")
                .supported_os(SupportedOS::Windows10..)
                .active_code_page(ActiveCodePage::Utf8)
                .dpi_awareness(DpiAwareness::PerMonitorV2)
                .long_path_aware(Setting::Enabled),
        )
        .expect("unable to embed manifest");
        // The icon of the exe, the windows and the shortcuts: the same picture as the
        // Android app (two speech bubbles on green).
        embed_resource::compile("app.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("unable to embed the icon");
    }
    // which state of the program a log or a measurement comes from
    let commit = std::env::var("GITHUB_SHA").unwrap_or_default();
    let short = commit.get(..7).unwrap_or("local");
    println!("cargo:rustc-env=MAGI_COMMIT={short}");
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=magi.ico");
}
