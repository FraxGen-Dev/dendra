use std::path::Path;

type Pt = (f32, f32);
const BRANCHES: [(Pt, Pt, Pt, f32); 4] = [
    ((32.0, 56.0), (32.0, 46.0), (32.0, 36.0), 5.4),
    ((32.0, 45.0), (32.0, 34.0), (18.0, 30.0), 5.4),
    ((32.0, 45.0), (32.0, 33.0), (45.0, 25.0), 5.4),
    ((31.5, 40.0), (33.0, 26.0), (29.0, 18.0), 4.6),
];

const DOTS: [(f32, f32, f32, [f32; 3]); 5] = [
    (16.0, 28.0, 7.4, [124.0, 203.0, 174.0]),
    (28.0, 14.0, 5.8, [185.0, 162.0, 240.0]),
    (47.0, 22.0, 10.0, [247.0, 164.0, 93.0]),
    (44.0, 22.0, 1.8, INK),
    (50.6, 22.0, 1.8, INK),
];

const INK: [f32; 3] = [38.0, 34.0, 43.0];
const GROUND: [f32; 3] = [23.0, 70.0, 76.0];
const CORNER: f32 = 17.0;
const CREAM: [f32; 3] = [243.0, 239.0, 230.0];

const SIZES: [u32; 5] = [16, 24, 32, 48, 64];
const SAMPLES: u32 = 6;

fn seg_dist(px: f32, py: f32, (x1, y1): Pt, (x2, y2): Pt) -> f32 {
    let (dx, dy) = (x2 - x1, y2 - y1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((px - x1) * dx + (py - y1) * dy) / len2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (x1 + t * dx, y1 + t * dy);
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

fn curve_dist(x: f32, y: f32, a: Pt, c: Pt, b: Pt) -> f32 {
    let at = |i: u32| {
        let t = i as f32 / 12.0;
        let u = 1.0 - t;
        (
            u * u * a.0 + 2.0 * u * t * c.0 + t * t * b.0,
            u * u * a.1 + 2.0 * u * t * c.1 + t * t * b.1,
        )
    };
    (0..12)
        .map(|i| seg_dist(x, y, at(i), at(i + 1)))
        .fold(f32::MAX, f32::min)
}

fn color_at(x: f32, y: f32) -> Option<[f32; 3]> {
    for &(cx, cy, r, c) in DOTS.iter().rev() {
        if (x - cx).powi(2) + (y - cy).powi(2) <= r * r {
            return Some(c);
        }
    }
    if BRANCHES
        .iter()
        .any(|&(a, c, b, w)| curve_dist(x, y, a, c, b) <= w / 2.0)
    {
        return Some(CREAM);
    }
    let dx = (CORNER - x).max(x - (64.0 - CORNER)).max(0.0);
    let dy = (CORNER - y).max(y - (64.0 - CORNER)).max(0.0);
    (dx * dx + dy * dy <= CORNER * CORNER).then_some(GROUND)
}

fn render(s: u32) -> Vec<[u8; 4]> {
    let scale = 64.0 / s as f32;
    let n = (SAMPLES * SAMPLES) as f32;
    let mut px = Vec::with_capacity((s * s) as usize);
    for y in 0..s {
        for x in 0..s {
            let (mut r, mut g, mut b, mut hit) = (0.0, 0.0, 0.0, 0.0);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let fx = (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32) * scale;
                    let fy = (y as f32 + (sy as f32 + 0.5) / SAMPLES as f32) * scale;
                    if let Some(c) = color_at(fx, fy) {
                        r += c[0];
                        g += c[1];
                        b += c[2];
                        hit += 1.0;
                    }
                }
            }
            if hit == 0.0 {
                px.push([0, 0, 0, 0]);
            } else {
                let a = (hit / n * 255.0).round() as u8;
                px.push([
                    (b / hit).round() as u8,
                    (g / hit).round() as u8,
                    (r / hit).round() as u8,
                    a,
                ]);
            }
        }
    }
    px
}

fn icon_image(s: u32) -> Vec<u8> {
    let px = render(s);
    let mask_row = s.div_ceil(32) * 4;
    let xor = s * s * 4;
    let and = mask_row * s;
    let mut v = Vec::new();
    for x in [40u32, s, 2 * s] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.extend_from_slice(&1u16.to_le_bytes()); // planes
    v.extend_from_slice(&32u16.to_le_bytes()); // bit count
    v.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    v.extend_from_slice(&(xor + and).to_le_bytes());
    v.extend_from_slice(&[0; 16]);
    for y in (0..s).rev() {
        for x in 0..s {
            v.extend_from_slice(&px[(y * s + x) as usize]);
        }
    }
    for y in (0..s).rev() {
        let mut row = vec![0u8; mask_row as usize];
        for x in 0..s {
            if px[(y * s + x) as usize][3] == 0 {
                row[(x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
        v.extend_from_slice(&row);
    }
    v
}

fn entry(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    for x in [0xFFFF, kind, 0xFFFF, id] {
        out.extend_from_slice(&u16::to_le_bytes(x));
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&[0; 8]); // Version, Characteristics
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

pub fn write_res(dir: &Path) -> std::path::PathBuf {
    let mut res = Vec::new();
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    res.extend_from_slice(&[0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0]);
    res.extend_from_slice(&[0; 16]);
    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    for (i, &s) in SIZES.iter().enumerate() {
        let id = i as u16 + 1;
        let img = icon_image(s);
        entry(&mut res, 3, id, 0x1010, &img);
        group.extend_from_slice(&[s as u8, s as u8, 0, 0]);
        group.extend_from_slice(&1u16.to_le_bytes());
        group.extend_from_slice(&32u16.to_le_bytes());
        group.extend_from_slice(&(img.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    // MOVEABLE | PURE | DISCARDABLE.
    entry(&mut res, 14, 1, 0x1030, &group);
    let path = dir.join("dendra-icon.res");
    std::fs::write(&path, res).unwrap();
    path
}
