//! Windows resources for the two programs people run: an icon (shown in Explorer, the Start
//! menu and on shortcuts), version details (Properties → Details) and a manifest (runs
//! without administrator rights, as a modern Windows app).
//!
//! The .res file is written here byte by byte, so building needs no resource compiler; the
//! MSVC linker takes it as it is.

#[path = "src/icon_art.rs"]
mod icon_art;

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon_art.rs");
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("windows-msvc") {
        return;
    }
    let out = std::env::var("OUT_DIR").unwrap();
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    for (bin, desc, file) in [("localapi", "LocalAPI", "localapi.exe"), ("localapi-setup", "LocalAPI Setup", "localapi-setup.exe")] {
        let res = Path::new(&out).join(format!("{bin}.res"));
        std::fs::write(&res, resources(desc, file, &version)).unwrap();
        println!("cargo:rustc-link-arg-bin={bin}={}", res.display());
    }
}

const SIZES: [usize; 7] = [16, 20, 24, 32, 48, 64, 256];

fn resources(desc: &str, file: &str, version: &str) -> Vec<u8> {
    let mut r = Vec::new();
    entry(&mut r, 0, 0, 0, &[]);
    for (i, n) in SIZES.iter().enumerate() {
        entry(&mut r, 3, i as u16 + 1, 0x0409, &dib(*n));
    }
    let mut group = vec![0, 0, 1, 0];
    group.extend((SIZES.len() as u16).to_le_bytes());
    for (i, n) in SIZES.iter().enumerate() {
        let b = if *n >= 256 { 0 } else { *n as u8 };
        group.extend([b, b, 0, 0]);
        group.extend(1u16.to_le_bytes());
        group.extend(32u16.to_le_bytes());
        group.extend((dib(*n).len() as u32).to_le_bytes());
        group.extend((i as u16 + 1).to_le_bytes());
    }
    entry(&mut r, 14, 1, 0x0409, &group);
    entry(&mut r, 16, 1, 0x0409, &version_info(desc, file, version));
    entry(&mut r, 24, 1, 0x0409, manifest(desc, version).as_bytes());
    r
}

/// One resource: a fixed 32-byte header (numeric type and name), then its data, aligned.
fn entry(r: &mut Vec<u8>, typ: u16, name: u16, lang: u16, data: &[u8]) {
    r.extend((data.len() as u32).to_le_bytes());
    r.extend(32u32.to_le_bytes());
    r.extend([0xFF, 0xFF]);
    r.extend(typ.to_le_bytes());
    r.extend([0xFF, 0xFF]);
    r.extend(name.to_le_bytes());
    r.extend(0u32.to_le_bytes());
    r.extend((if typ == 0 { 0u16 } else { 0x1030 }).to_le_bytes());
    r.extend(lang.to_le_bytes());
    r.extend(0u32.to_le_bytes());
    r.extend(0u32.to_le_bytes());
    r.extend(data);
    pad4(r);
}

fn pad4(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

/// An icon image: a 32-bit bottom-up bitmap (twice as tall, for the empty AND mask).
fn dib(n: usize) -> Vec<u8> {
    let px = icon_art::icon_rgba(n);
    let mask_row = n.div_ceil(32) * 4;
    let mut d = Vec::new();
    for v in [40u32, n as u32, 2 * n as u32] {
        d.extend(v.to_le_bytes());
    }
    d.extend(1u16.to_le_bytes());
    d.extend(32u16.to_le_bytes());
    d.extend(0u32.to_le_bytes());
    d.extend(((n * n * 4 + mask_row * n) as u32).to_le_bytes());
    d.extend([0u8; 16]);
    for y in (0..n).rev() {
        for x in 0..n {
            let i = (y * n + x) * 4;
            d.extend([px[i + 2], px[i + 1], px[i], px[i + 3]]);
        }
    }
    d.extend(vec![0u8; mask_row * n]);
    d
}

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect()
}

/// A version-info block: length, value length, type, key, value and children, each aligned.
fn block(key: &str, value: &[u8], value_len: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend(value_len.to_le_bytes());
    b.extend((text as u16).to_le_bytes());
    b.extend(wide(key));
    pad4(&mut b);
    b.extend(value);
    for c in children {
        pad4(&mut b);
        b.extend(c);
    }
    let len = b.len() as u16;
    b[0..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn version_info(desc: &str, file: &str, version: &str) -> Vec<u8> {
    let p: Vec<u32> = version.split('.').map(|x| x.parse().unwrap_or(0)).chain([0, 0, 0]).take(3).collect();
    let (ms, ls) = ((p[0] << 16) | p[1], p[2] << 16);
    let mut fixed = Vec::new();
    for v in [0xFEEF04BDu32, 0x0001_0000, ms, ls, ms, ls, 0x3F, 0, 0x0004_0004, 1, 0, 0, 0] {
        fixed.extend(v.to_le_bytes());
    }
    let full = format!("{}.{}.{}.0", p[0], p[1], p[2]);
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "LocalAPI"),
        ("FileDescription", desc),
        ("FileVersion", full.as_str()),
        ("InternalName", file.trim_end_matches(".exe")),
        ("OriginalFilename", file),
        ("ProductName", "LocalAPI"),
        ("ProductVersion", version),
    ]
    .iter()
    .map(|(k, v)| block(k, &wide(v), v.encode_utf16().count() as u16 + 1, true, &[]))
    .collect();
    let table = block("040904b0", &[], 0, true, &strings);
    let sfi = block("StringFileInfo", &[], 0, true, &[table]);
    let mut tr = Vec::new();
    tr.extend(0x0409u16.to_le_bytes());
    tr.extend(0x04b0u16.to_le_bytes());
    let var = block("Translation", &tr, 4, false, &[]);
    let vfi = block("VarFileInfo", &[], 0, true, &[var]);
    block("VS_VERSION_INFO", &fixed, fixed.len() as u16, false, &[sfi, vfi])
}

fn manifest(desc: &str, version: &str) -> String {
    let name = desc.replace(' ', ".");
    let v = format!("{}.0", version.split('.').chain(["0", "0"]).take(3).collect::<Vec<_>>().join("."));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="{name}" version="{v}"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/></application>
  </compatibility>
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
</assembly>
"#
    )
}
