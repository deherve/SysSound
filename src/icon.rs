// SysSound icon: red (same as the interface accent) rounded square with white equalizer bars (drawn in code).
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let mut px = vec![0u8; (size * size * 4) as usize];
    let n = size as f32;
    let r = n * 0.22; // corner radius
    let bg = (96u8, 16u8, 62u8); // deep pink-violet
    let accent = (243u8, 41u8, 128u8); // the interface's pink
    let bar_heights = [0.42f32, 0.66, 0.86, 0.58, 0.74, 0.46];
    let bar_w = n * 0.075;
    let gap = n * 0.045;
    let total = bar_heights.len() as f32 * bar_w + (bar_heights.len() as f32 - 1.0) * gap;
    let start_x = (n - total) / 2.0;
    let base_y = n * 0.78;

    let inside_round = |x: f32, y: f32| -> bool {
        let cx = x.clamp(r, n - r);
        let cy = y.clamp(r, n - r);
        let dx = x - cx;
        let dy = y - cy;
        dx * dx + dy * dy <= r * r || (x > r && x < n - r && y > 0.0 && y < n) || (y > r && y < n - r && x > 0.0 && x < n)
    };

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let idx = ((y * size + x) * 4) as usize;
            if !inside_round(fx, fy) {
                continue; // transparent outside rounded square
            }
            // vertical gradient navy -> indigo
            let t = fy / n;
            let mut c = (
                lerp(bg.0, accent.0, t * 0.6),
                lerp(bg.1, accent.1, t * 0.6),
                lerp(bg.2, accent.2, t * 0.6),
            );

            // equalizer bars
            for (i, h) in bar_heights.iter().enumerate() {
                let bx = start_x + i as f32 * (bar_w + gap);
                let bh = n * h;
                let by = base_y - bh;
                if fx >= bx && fx <= bx + bar_w && fy >= by && fy <= base_y {
                    c = (245, 246, 255);
                }
            }
            px[idx] = c.0;
            px[idx + 1] = c.1;
            px[idx + 2] = c.2;
            px[idx + 3] = 255;
        }
    }
    px
}

/// Tray icon while everything is muted: the normal icon in dull grey with a red "no entry" sign over it.
pub fn icon_rgba_muted(size: u32) -> Vec<u8> {
    let mut px = icon_rgba(size);
    let n = size as f32;
    let (c, ring_r, half) = (n / 2.0, n * 0.45, (n * 0.06).max(0.9)); // thin strokes: the icon stays readable underneath
    for y in 0..size {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            let g = (0.3 * px[i] as f32 + 0.59 * px[i + 1] as f32 + 0.11 * px[i + 2] as f32) * 0.55 + 25.0;
            if px[i + 3] > 0 {
                px[i] = g as u8;
                px[i + 1] = g as u8;
                px[i + 2] = g as u8;
            }
            let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let d = (dx * dx + dy * dy).sqrt();
            // ring + the diagonal bar (top-left to bottom-right), 1 px anti-aliased edges
            let ring = (half - (d - ring_r).abs() + 0.5).clamp(0.0, 1.0);
            let bar = if d < ring_r { (half - ((dx - dy).abs() / 2f32.sqrt()) + 0.5).clamp(0.0, 1.0) } else { 0.0 };
            let a = ring.max(bar);
            if a > 0.0 {
                let mix = |old: u8, new: u8| (old as f32 * (1.0 - a) + new as f32 * a) as u8;
                px[i] = mix(px[i], 225);
                px[i + 1] = mix(px[i + 1], 30);
                px[i + 2] = mix(px[i + 2], 30);
                px[i + 3] = px[i + 3].max((a * 255.0) as u8);
            }
        }
    }
    px
}

fn lerp(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t.clamp(0.0, 1.0)) as u8
}

/// Build an .ico file (BMP-based, multiple sizes) from the procedural icon.
pub fn write_ico(path: &std::path::Path) -> std::io::Result<()> {
    let sizes = [16u32, 32u32, 48u32, 64u32, 256u32];
    let mut images = Vec::new();
    for &s in &sizes {
        images.push((s, icon_rgba(s)));
    }
    let mut out: Vec<u8> = Vec::new();
    // ICONDIR
    out.extend_from_slice(&[0, 0, 1, 0]); // reserved, type=icon
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let header_size = 6 + 16 * images.len() as u32;
    let mut offset = header_size;
    let mut blobs = Vec::new();
    for (s, rgba) in &images {
        // BITMAPINFOHEADER (40 bytes) + BGRA bottom-up + AND mask (1bpp padded)
        let mut blob = Vec::new();
        let hdr = 40u32;
        blob.extend_from_slice(&hdr.to_le_bytes());
        blob.extend_from_slice(&(*s as i32).to_le_bytes());
        blob.extend_from_slice(&((*s * 2) as i32).to_le_bytes()); // XOR + AND
        blob.extend_from_slice(&1u16.to_le_bytes()); // planes
        blob.extend_from_slice(&32u16.to_le_bytes()); // bpp
        blob.extend_from_slice(&0u32.to_le_bytes()); // compression
        let xor_len = (*s) * (*s) * 4;
        let mask_row = ((*s + 31) / 32) * 4;
        let and_len = mask_row * (*s);
        blob.extend_from_slice(&(xor_len + and_len).to_le_bytes()); // biSizeImage
        blob.extend_from_slice(&[0u8; 16]); // rest of header
        // pixels bottom-up BGRA
        for y in (0..*s).rev() {
            for x in 0..*s {
                let i = ((y * (*s) + x) * 4) as usize;
                blob.push(rgba[i + 2]);
                blob.push(rgba[i + 1]);
                blob.push(rgba[i]);
                blob.push(rgba[i + 3]);
            }
        }
        // AND mask rows (0 = opaque)
        blob.extend(std::iter::repeat(0u8).take(and_len as usize));
        blobs.push(blob);
    }
    // ICONDIR entries
    for (i, (s, _)) in images.iter().enumerate() {
        let dim = if *s >= 256 { 0u8 } else { *s as u8 };
        out.push(dim);
        out.push(dim);
        out.push(0); // palette
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(blobs[i].len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += blobs[i].len() as u32;
    }
    for b in &blobs {
        out.extend_from_slice(b);
    }
    std::fs::write(path, out)
}
#[cfg(test)]
mod tests {
    // Manuel : écrit les icônes normale / muette (64 px et 16 px) dans shots/ pour les regarder.
    #[test]
    #[ignore]
    fn dump_ico() {
        super::write_ico(std::path::Path::new("installer/SysSound.ico")).unwrap();
    }

    #[test]
    #[ignore]
    fn dump_icons() {
        for (n, s) in [("ok64", super::icon_rgba(64)), ("mute64", super::icon_rgba_muted(64)), ("ok16", super::icon_rgba(16)), ("mute16", super::icon_rgba_muted(16)), ("mute32", super::icon_rgba_muted(32))] {
            std::fs::write(format!("shots/icon_{n}.rgba"), s).unwrap();
        }
    }
}
