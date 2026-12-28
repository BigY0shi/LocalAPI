//! LocalAPI's icon, drawn at any size: a lilac disc with a mint ring and a glowing white
//! core. Shared by the window and tray icon (main.rs) and the program file's icon (build.rs).

/// RGBA pixels (n × n, straight alpha), smoothed at every edge.
pub fn icon_rgba(n: usize) -> Vec<u8> {
    let s = n as f32 / 64.0;
    let c = n as f32 / 2.0;
    let disc = 30.0 * s;
    let ring_r = 18.5 * s;
    let ring_w = (2.8 * s).max(1.2);
    let core = (6.5 * s).max(1.6);
    let glow = 13.0 * s;
    let indigo = [165.0, 146.0, 232.0];
    let purple = [205.0, 187.0, 255.0];
    let mint = [168.0, 220.0, 201.0];
    let deep = [92.0, 74.0, 160.0];
    let mut out = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let d = (dx * dx + dy * dy).sqrt();
            let a = (disc - d + 0.5).clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }
            // Light from the top left, a deeper rim.
            let t = ((dx + dy) / (2.0 * disc) + 0.5).clamp(0.0, 1.0);
            let mut col = mix(purple, indigo, t);
            col = mix(col, deep, ((d / disc - 0.55) / 0.45).clamp(0.0, 1.0) * 0.55);
            let ring = (ring_w / 2.0 - (d - ring_r).abs() + 0.5).clamp(0.0, 1.0);
            col = mix(col, mint, ring);
            let g = ((glow - d) / (glow - core)).clamp(0.0, 1.0);
            col = mix(col, [255.0, 255.0, 255.0], g * g * 0.6);
            let k = (core - d + 0.5).clamp(0.0, 1.0);
            col = mix(col, [255.0, 255.0, 255.0], k);
            let i = (y * n + x) * 4;
            out[i] = col[0].round() as u8;
            out[i + 1] = col[1].round() as u8;
            out[i + 2] = col[2].round() as u8;
            out[i + 3] = (a * 255.0).round() as u8;
        }
    }
    out
}

fn mix(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}
