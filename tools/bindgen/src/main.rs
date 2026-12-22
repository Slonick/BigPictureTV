//! Regenerates `src/winui/bindings.rs`, the Rust view of the WinUI 3 controls
//! that the app uses. Only needed when `types.txt` changes.
//!
//! 1. Download these NuGet packages (a .nupkg is a zip file) and copy the
//!    `.winmd` files from their `metadata` folders into `tools/bindgen/metadata`:
//!    Microsoft.WindowsAppSDK.WinUI, Microsoft.WindowsAppSDK.InteractiveExperiences
//!    and Microsoft.WindowsAppSDK.Foundation (2.7.2 was used), plus
//!    `Microsoft.Web.WebView2.Core.winmd` from Microsoft.Web.WebView2.
//! 2. Run `cargo run --manifest-path tools/bindgen/Cargo.toml` from the
//!    repository root.

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let metadata = dir.join("metadata");
    let out = dir.join("../../src/winui/bindings.rs");

    let mut args: Vec<String> = [
        "--in",
        "default",
        metadata.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--full",
        "--modules",
        "--implement",
        "Microsoft.UI.Xaml.IApplicationOverrides",
        "Microsoft.UI.Xaml.Markup.IXamlMetadataProvider",
        "--filter",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();

    let types = std::fs::read_to_string(dir.join("types.txt")).expect("types.txt");
    args.extend(
        types
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("//"))
            .map(str::to_string),
    );

    windows_bindgen::bindgen(args);

    println!("generated {} ({} bytes)", out.display(), std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0));
}
