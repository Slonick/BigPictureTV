//! Puts the icon, the version information and the application manifest into
//! the program file.
//!
//! The usual way is a resource script compiled by a tool from the Windows SDK.
//! The compiled format is simple, so it is written here directly and the
//! build needs nothing but Rust.

use std::path::Path;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;
const ENGLISH_US: u16 = 0x0409;

fn push_resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    // 0xFFFF means that a number follows instead of a name.
    for number in [0xFFFF, kind, 0xFFFF, id] {
        out.extend_from_slice(&number.to_le_bytes());
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // data version
    out.extend_from_slice(&0x1030u16.to_le_bytes()); // memory flags, ignored by Windows
    out.extend_from_slice(&ENGLISH_US.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // version
    out.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn push_icon(out: &mut Vec<u8>, ico: &[u8], group_id: u16) {
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut group = Vec::new();
    group.extend_from_slice(&ico[..6]);
    for index in 0..count {
        let entry = &ico[6 + index * 16..6 + index * 16 + 16];
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        let image_id = index as u16 + 1;
        push_resource(out, RT_ICON, image_id, &ico[offset..offset + size]);
        // In the program file the entry ends with the image's number instead
        // of its position in the .ico file.
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&image_id.to_le_bytes());
    }
    push_resource(out, RT_GROUP_ICON, group_id, &group);
}

/// One entry of the version information: its length, the length of the value,
/// the kind of the value, the name, the value and the entries inside it.
fn version_entry(name: &str, value: &[u8], is_text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    fn align(out: &mut Vec<u8>) {
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    // The length of a text is counted in characters.
    let value_length = if is_text { value.len() / 2 } else { value.len() };
    let mut out = vec![0, 0];
    out.extend_from_slice(&(value_length as u16).to_le_bytes());
    out.extend_from_slice(&u16::from(is_text).to_le_bytes());
    out.extend_from_slice(&utf16(name));
    align(&mut out);
    out.extend_from_slice(value);
    for child in children {
        align(&mut out);
        out.extend_from_slice(child);
    }
    let length = out.len() as u16;
    out[..2].copy_from_slice(&length.to_le_bytes());
    out
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// What Windows shows on the Details page of the file's properties.
fn version_info(version: &str) -> Vec<u8> {
    const UNICODE: u16 = 1200;

    let mut numbers = version.split('.').map(|part| part.parse::<u32>().expect("a version like 1.2.3"));
    let mut next = || numbers.next().unwrap_or(0);
    let (high, low) = (next() << 16 | next(), next() << 16);
    // VS_FIXEDFILEINFO: signature, structure version, file version, product
    // version, flags mask, flags, Windows NT, program, subtype, date.
    let fixed = [0xFEEF_04BD, 0x0001_0000, high, low, high, low, 0x3F, 0, 0x0004_0004, 1, 0, 0, 0];
    let fixed: Vec<u8> = fixed.iter().flat_map(|number: &u32| number.to_le_bytes()).collect();

    let texts = [
        ("CompanyName", "Slonick"),
        ("FileDescription", "BigPictureTV"),
        ("FileVersion", version),
        ("InternalName", "BigPictureTV"),
        ("LegalCopyright", "Copyright \u{a9} Slonick. Licensed under GPL-3.0."),
        ("OriginalFilename", "BigPictureTV.exe"),
        ("ProductName", "BigPictureTV"),
        ("ProductVersion", version),
    ]
    .map(|(name, value)| version_entry(name, &utf16(value), true, &[]));
    let table = version_entry(&format!("{ENGLISH_US:04x}{UNICODE:04x}"), &[], true, &texts);
    let language: Vec<u8> = [ENGLISH_US, UNICODE].iter().flat_map(|number| number.to_le_bytes()).collect();
    version_entry(
        "VS_VERSION_INFO",
        &fixed,
        false,
        &[
            version_entry("StringFileInfo", &[], true, &[table]),
            version_entry("VarFileInfo", &[], true, &[version_entry("Translation", &language, false, &[])]),
        ],
    )
}

fn manifest(version: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Slonick.BigPictureTV" version="{version}.0"/>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
  <asmv3:application>
    <asmv3:windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </asmv3:windowsSettings>
  </asmv3:application>
  <asmv3:trustInfo>
    <asmv3:security>
      <asmv3:requestedPrivileges>
        <asmv3:requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </asmv3:requestedPrivileges>
    </asmv3:security>
  </asmv3:trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#
    )
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/app.ico");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }

    let mut resources = Vec::new();
    // Every compiled resource file starts with an empty entry.
    resources.extend_from_slice(&0u32.to_le_bytes());
    resources.extend_from_slice(&32u32.to_le_bytes());
    resources.extend_from_slice(&[0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0]);
    resources.extend_from_slice(&[0u8; 16]);

    let ico = std::fs::read("assets/app.ico").expect("assets/app.ico");
    push_icon(&mut resources, &ico, 1);
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    push_resource(&mut resources, RT_VERSION, 1, &version_info(&version));
    push_resource(&mut resources, RT_MANIFEST, 1, manifest(&version).as_bytes());

    let out_dir = std::env::var("OUT_DIR").unwrap();
    let path = Path::new(&out_dir).join("app.res");
    std::fs::write(&path, resources).expect("write app.res");
    println!("cargo:rustc-link-arg-bins={}", path.display());
    // The manifest is in the resources, so the linker must not add its own.
    println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
}
