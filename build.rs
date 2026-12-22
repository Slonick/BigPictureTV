//! Puts the icon and the application manifest into the program file.
//!
//! The usual way is a resource script compiled by a tool from the Windows SDK.
//! The compiled format is simple, so it is written here directly and the
//! build needs nothing but Rust.

use std::path::Path;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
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
    push_resource(&mut resources, RT_MANIFEST, 1, manifest(&version).as_bytes());

    let out_dir = std::env::var("OUT_DIR").unwrap();
    let path = Path::new(&out_dir).join("app.res");
    std::fs::write(&path, resources).expect("write app.res");
    println!("cargo:rustc-link-arg-bins={}", path.display());
    // The manifest is in the resources, so the linker must not add its own.
    println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
}
