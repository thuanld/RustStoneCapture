use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=app.manifest");
    // Loaded only by the short-lived child processes, never by the resident one.
    for dll in ["comdlg32.dll", "ole32.dll", "dwmapi.dll", "comctl32.dll", "gdiplus.dll", "d2d1.dll", "dwrite.dll", "uxtheme.dll"] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{dir}\\app.manifest");
    let res = Path::new(&std::env::var("OUT_DIR").unwrap()).join("icon.res");
    std::fs::write(&res, icon_res()).unwrap();
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// The icon is drawn here and written as a compiled resource file, so no resource compiler is needed.
fn icon_res() -> Vec<u8> {
    const SIZES: [u32; 5] = [16, 20, 24, 32, 48];
    let mut out = Vec::new();
    entry(&mut out, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    for (i, n) in SIZES.into_iter().enumerate() {
        let image = icon_image(n);
        group.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        group.extend((image.len() as u32).to_le_bytes());
        group.extend((i as u16 + 1).to_le_bytes());
        entry(&mut out, 3, i as u16 + 1, &image);
    }
    entry(&mut out, 14, 1, &group);
    out
}

fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for n in [0xFFFF, kind, 0xFFFF, id] {
        out.extend(n.to_le_bytes());
    }
    // Data version, memory flags, language, version, characteristics.
    out.extend([0; 16]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

/// Orange rounded square with four white corner brackets, as a 32-bit icon bitmap.
fn icon_image(n: u32) -> Vec<u8> {
    let mut v = Vec::new();
    for x in [40, n, n * 2] {
        v.extend(x.to_le_bytes());
    }
    v.extend([1, 0, 32, 0]);
    v.extend([0; 24]);
    for y in (0..n).rev() {
        for x in 0..n {
            // Sixteen samples per pixel give smooth edges.
            let (mut back, mut white) = (0u32, 0u32);
            for s in 0..16 {
                let at = |p: u32, s: u32| (p as f32 + (s as f32 + 0.5) / 4.0) / n as f32;
                let (a, b) = ((at(x, s % 4) - 0.5).abs(), (at(y, s / 4) - 0.5).abs());
                let corner = ((a - 0.32).max(0.0), (b - 0.32).max(0.0));
                if corner.0.hypot(corner.1) <= 0.18 {
                    back += 1;
                    let (far, near) = (a.max(b), a.min(b));
                    if (0.2..=0.31).contains(&far) && near >= 0.1 {
                        white += 1;
                    }
                }
            }
            let mix = |c: u32| (c * (back - white) + 255 * white).checked_div(back).unwrap_or(0) as u8;
            v.extend([mix(0x1E), mix(0x40), mix(0xC8), (back * 255 / 16) as u8]);
        }
    }
    // The old one-bit mask: unused with alpha, but required.
    v.resize(v.len() + (n.div_ceil(32) * 4 * n) as usize, 0);
    v
}
