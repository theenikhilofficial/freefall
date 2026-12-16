//! Pure OS-neutral artwork renderer for WindowsFall's Cobalt blue-and-white mark.
//!
//! Original motif: a **falling cursor arrow with a short trail of dots** (not a
//! paper plane, not four squares, not a droplet). Every colour comes exclusively
//! from [`freefall_client_core::theme::Palette`] — zero hard-coded colour
//! literals live in this module.
//!
//! Renders supersampled straight-RGBA buffers for Win32 tray icons (`16x16` and
//! `32x32`), the contact sheet PNG, multi-size `.ico`, and WiX installer BMPs.

use freefall_client_core::theme::{BLACK, CompanionState, Palette, Rgb, StateGlyph, WHITE};

/// Pixel buffer in straight (non-premultiplied) RGBA order, top-down.
#[derive(Debug, Clone)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbaImage {
    pub fn new(width: u32, height: u32, fill: (Rgb, u8)) -> Self {
        let mut data = vec![0u8; (width * height * 4) as usize];
        let (c, a) = fill;
        for px in data.chunks_exact_mut(4) {
            px[0] = c.r();
            px[1] = c.g();
            px[2] = c.b();
            px[3] = a;
        }
        RgbaImage { width, height, data }
    }

    pub fn blend_px(&mut self, x: i32, y: i32, color: Rgb, alpha: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 || alpha <= 0.0 {
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        let idx = ((y as u32 * self.width + x as u32) * 4) as usize;
        let dst_a = self.data[idx + 3] as f32 / 255.0;
        let out_a = a + dst_a * (1.0 - a);
        if out_a <= 0.0 {
            return;
        }
        let blend = |sc: u8, dc: u8| -> u8 {
            let s = sc as f32 / 255.0;
            let d = dc as f32 / 255.0;
            (((s * a + d * dst_a * (1.0 - a)) / out_a) * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        self.data[idx] = blend(color.r(), self.data[idx]);
        self.data[idx + 1] = blend(color.g(), self.data[idx + 1]);
        self.data[idx + 2] = blend(color.b(), self.data[idx + 2]);
        self.data[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    pub fn blit_over(&mut self, src: &RgbaImage, ox: i32, oy: i32) {
        for sy in 0..src.height {
            for sx in 0..src.width {
                let i = ((sy * src.width + sx) * 4) as usize;
                let a = src.data[i + 3] as f32 / 255.0;
                if a > 0.0 {
                    let c = Rgb::from_bytes(src.data[i], src.data[i + 1], src.data[i + 2]);
                    self.blend_px(ox + sx as i32, oy + sy as i32, c, a);
                }
            }
        }
    }

    pub fn blit_scaled_nearest(&mut self, src: &RgbaImage, ox: i32, oy: i32, scale: u32) {
        for sy in 0..src.height {
            for sx in 0..src.width {
                let i = ((sy * src.width + sx) * 4) as usize;
                let a = src.data[i + 3] as f32 / 255.0;
                if a <= 0.0 {
                    continue;
                }
                let c = Rgb::from_bytes(src.data[i], src.data[i + 1], src.data[i + 2]);
                for dy in 0..scale {
                    for dx in 0..scale {
                        self.blend_px(ox + (sx * scale + dx) as i32, oy + (sy * scale + dy) as i32, c, a);
                    }
                }
            }
        }
    }

    /// Convert to premultiplied BGRA `u32` words for a top-down Win32 DIB section.
    pub fn to_premultiplied_bgra(&self) -> Vec<u32> {
        self.data
            .chunks_exact(4)
            .map(|px| Rgb::from_bytes(px[0], px[1], px[2]).to_premultiplied_bgra(px[3]))
            .collect()
    }
}

/// Signed distance to a rounded rectangle centred at `(0.5, 0.5)`.
fn sdf_round_rect(x: f32, y: f32, half_w: f32, half_h: f32, r: f32) -> f32 {
    let qx = (x - 0.5).abs() - (half_w - r);
    let qy = (y - 0.5).abs() - (half_h - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let len_sq = abx * abx + aby * aby;
    let t = if len_sq > 0.0 {
        (((px - ax) * abx + (py - ay) * aby) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let cx = ax + t * abx;
    let cy = ay + t * aby;
    ((px - cx) * (px - cx) + (py - cy) * (py - cy)).sqrt()
}

fn cross(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    ax * by - ay * bx
}

fn point_in_triangle(px: f32, py: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let d1 = cross(b.0 - a.0, b.1 - a.1, px - a.0, py - a.1);
    let d2 = cross(c.0 - b.0, c.1 - b.1, px - b.0, py - b.1);
    let d3 = cross(a.0 - c.0, a.1 - c.1, px - c.0, py - c.1);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

/// Crisp geometric falling cursor arrow pointing down-right (original WindowsFall mark).
fn in_falling_arrow(x: f32, y: f32) -> bool {
    let tip = (0.79, 0.79);
    let right_wing = (0.67, 0.41);
    let bottom_wing = (0.41, 0.67);
    let notch = (0.54, 0.54);
    point_in_triangle(x, y, tip, right_wing, notch) || point_in_triangle(x, y, tip, notch, bottom_wing)
}

/// Trail dots descending from top-left toward the falling arrow.
fn trail_dot_alpha(x: f32, y: f32, count: usize) -> f32 {
    let dots: [(f32, f32, f32, f32); 3] = [
        (0.45, 0.45, 0.068, 1.0),
        (0.33, 0.33, 0.054, 0.78),
        (0.22, 0.22, 0.040, 0.54),
    ];
    let mut best = 0.0f32;
    for &(cx, cy, r, a) in dots.iter().take(count) {
        let d = ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt();
        if d <= r && a > best {
            best = a;
        }
    }
    best
}

fn fill_rect(img: &mut RgbaImage, x0: i32, y0: i32, w: i32, h: i32, color: Rgb) {
    for y in y0..(y0 + h) {
        for x in x0..(x0 + w) {
            img.blend_px(x, y, color, 1.0);
        }
    }
}

/// Render the original WindowsFall app icon (rounded Cobalt tile + white rim +
/// falling cursor arrow + 3-dot trail). Works cleanly from `16` to `256` px.
pub fn render_app_icon_rgba(size: u32, palette: &Palette) -> RgbaImage {
    let ss = if size <= 64 { 4 } else { 2 };
    let mut out = RgbaImage::new(size, size, (BLACK, 0));
    let top_color = palette.primary;
    let bot_color = palette.primary_pressed;
    let fg = WHITE;
    let rim = palette.icon_rim;
    let aa = 1.0 / (size as f32 * ss as f32);

    for py in 0..size {
        for px in 0..size {
            let mut acc_r = 0.0f32;
            let mut acc_g = 0.0f32;
            let mut acc_b = 0.0f32;
            let mut acc_a = 0.0f32;
            let samples = (ss * ss) as f32;

            for sy in 0..ss {
                for sx in 0..ss {
                    let x = (px as f32 + (sx as f32 + 0.5) / ss as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / ss as f32) / size as f32;
                    let d = sdf_round_rect(x, y, 0.45, 0.45, 0.22);
                    if d > aa {
                        continue;
                    }
                    let t = ((x + y) * 0.5).clamp(0.0, 1.0) as f64;
                    let mut col = if d >= -0.055 { rim } else { top_color.mix(bot_color, t) };
                    if d < -0.055 {
                        if in_falling_arrow(x, y) {
                            col = fg;
                        } else {
                            let da = trail_dot_alpha(x, y, 3);
                            if da > 0.0 {
                                col = col.mix(fg, da as f64);
                            }
                        }
                    }
                    acc_r += col.r() as f32;
                    acc_g += col.g() as f32;
                    acc_b += col.b() as f32;
                    acc_a += 1.0;
                }
            }

            if acc_a > 0.0 {
                let idx = ((py * size + px) * 4) as usize;
                out.data[idx] = (acc_r / acc_a).round().clamp(0.0, 255.0) as u8;
                out.data[idx + 1] = (acc_g / acc_a).round().clamp(0.0, 255.0) as u8;
                out.data[idx + 2] = (acc_b / acc_a).round().clamp(0.0, 255.0) as u8;
                out.data[idx + 3] = ((acc_a / samples) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Evaluate whether `(x, y)` lies inside the distinct glyph for `glyph`.
fn glyph_alpha(glyph: StateGlyph, x: f32, y: f32) -> f32 {
    match glyph {
        StateGlyph::CursorDot => {
            if in_falling_arrow(x, y) {
                1.0
            } else {
                let d = ((x - 0.31) * (x - 0.31) + (y - 0.31) * (y - 0.31)).sqrt();
                if d <= 0.085 { 1.0 } else { 0.0 }
            }
        }
        StateGlyph::VoiceRings => {
            // Bold mic dot + one crisp outer ring (stays razor-sharp at 16x16).
            let d = ((x - 0.5) * (x - 0.5) + (y - 0.5) * (y - 0.5)).sqrt();
            if d <= 0.12 || (0.23..=0.33).contains(&d) {
                1.0
            } else {
                0.0
            }
        }
        StateGlyph::ShimmerDots => {
            let centers = [(0.30f32, 0.50f32), (0.50, 0.50), (0.70, 0.50)];
            if centers
                .iter()
                .any(|&(cx, cy)| ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt() <= 0.082)
            {
                1.0
            } else {
                0.0
            }
        }
        StateGlyph::TrailArrow => {
            if in_falling_arrow(x, y) {
                1.0
            } else {
                trail_dot_alpha(x, y, 2)
            }
        }
        StateGlyph::CountdownRing => {
            let dx = x - 0.5;
            let dy = y - 0.5;
            let d = (dx * dx + dy * dy).sqrt();
            let ang = dy.atan2(dx);
            // 270-degree open countdown arc + center pip.
            if d <= 0.08 || ((0.21..=0.31).contains(&d) && !(ang > -1.45 && ang < 0.05)) {
                1.0
            } else {
                0.0
            }
        }
        StateGlyph::PauseBars => {
            let in_y = (0.28..=0.72).contains(&y);
            let left = (0.31..=0.44).contains(&x);
            let right = (0.56..=0.69).contains(&x);
            if in_y && (left || right) { 1.0 } else { 0.0 }
        }
        StateGlyph::Exclamation => {
            let stem = (0.435..=0.565).contains(&x) && (0.22..=0.57).contains(&y);
            let dot = ((x - 0.5) * (x - 0.5) + (y - 0.72) * (y - 0.72)).sqrt() <= 0.085;
            if stem || dot { 1.0 } else { 0.0 }
        }
        StateGlyph::Check => {
            let d1 = dist_to_segment(x, y, 0.26, 0.52, 0.43, 0.70);
            let d2 = dist_to_segment(x, y, 0.43, 0.70, 0.74, 0.33);
            if d1 <= 0.072 || d2 <= 0.072 { 1.0 } else { 0.0 }
        }
    }
}

/// Render a tray/companion state icon using `palette` tokens and a distinct
/// glyph per state. Crisp on light, dark, and high-contrast taskbars.
pub fn render_state_icon_rgba(state: CompanionState, palette: &Palette, size: u32) -> RgbaImage {
    let ss = 4u32;
    let vis = palette.for_state(state);
    let fill = vis.color;
    let glyph_color = palette.glyph_on_state(state);
    let rim = palette.icon_rim;
    let mut out = RgbaImage::new(size, size, (BLACK, 0));

    for py in 0..size {
        for px in 0..size {
            let mut acc_r = 0.0f32;
            let mut acc_g = 0.0f32;
            let mut acc_b = 0.0f32;
            let mut acc_a = 0.0f32;
            let samples = (ss * ss) as f32;

            for sy in 0..ss {
                for sx in 0..ss {
                    let x = (px as f32 + (sx as f32 + 0.5) / ss as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / ss as f32) / size as f32;
                    let d = sdf_round_rect(x, y, 0.45, 0.45, 0.24);
                    if d > 0.0 {
                        continue;
                    }
                    let mut col = if d >= -0.075 { rim } else { fill };
                    if d < -0.075 {
                        let ga = glyph_alpha(vis.glyph, x, y);
                        if ga > 0.0 {
                            col = col.mix(glyph_color, ga as f64);
                        }
                    }
                    acc_r += col.r() as f32;
                    acc_g += col.g() as f32;
                    acc_b += col.b() as f32;
                    acc_a += 1.0;
                }
            }

            if acc_a > 0.0 {
                let idx = ((py * size + px) * 4) as usize;
                out.data[idx] = (acc_r / acc_a).round().clamp(0.0, 255.0) as u8;
                out.data[idx + 1] = (acc_g / acc_a).round().clamp(0.0, 255.0) as u8;
                out.data[idx + 2] = (acc_b / acc_a).round().clamp(0.0, 255.0) as u8;
                out.data[idx + 3] = ((acc_a / samples) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Render a contact sheet comparing all 8 states across Light, Dark, and
/// High-Contrast backgrounds at both `32x32` and `16x16` (zoomed 2x + native).
pub fn render_contact_sheet() -> RgbaImage {
    let states = CompanionState::ALL;
    let rows = [Palette::light(), Palette::dark(), Palette::high_contrast_baseline()];
    let cell_w = 72u32;
    let cell_h = 84u32;
    let pad = 16u32;
    let width = pad * 2 + states.len() as u32 * cell_w;
    let height = pad * 2 + rows.len() as u32 * cell_h;
    let mut sheet = RgbaImage::new(width, height, (Palette::light().surface_raised, 255));

    for (ri, palette) in rows.iter().enumerate() {
        let ry = pad + ri as u32 * cell_h;
        fill_rect(
            &mut sheet,
            pad as i32,
            ry as i32,
            (states.len() as u32 * cell_w) as i32,
            (cell_h - 6) as i32,
            palette.surface,
        );
        for (ci, &st) in states.iter().enumerate() {
            let cx = pad + ci as u32 * cell_w;
            let icon32 = render_state_icon_rgba(st, palette, 32);
            let icon16 = render_state_icon_rgba(st, palette, 16);
            sheet.blit_over(&icon32, (cx + 20) as i32, (ry + 10) as i32);
            sheet.blit_over(&icon16, (cx + 10) as i32, (ry + 50) as i32);
            sheet.blit_scaled_nearest(&icon16, (cx + 34) as i32, (ry + 42) as i32, 2);
        }
    }
    sheet
}

/// Render WiX `493x58` top banner BMP artwork (clean white strip + Cobalt mark).
pub fn render_wix_banner() -> RgbaImage {
    let (w, h) = (493u32, 58u32);
    let p = Palette::light();
    let mut img = RgbaImage::new(w, h, (WHITE, 255));
    // Cobalt top hairline accent + right-side blue wash gradient.
    fill_rect(&mut img, 0, 0, w as i32, 4, p.primary);
    for x in 0..w {
        let t = (x as f64 / (w - 1) as f64).powf(2.4);
        let c = WHITE.mix(p.primary_subtle, t);
        for y in 4..(h - 1) {
            img.blend_px(x as i32, y as i32, c, 1.0);
        }
    }
    fill_rect(&mut img, 0, (h - 1) as i32, w as i32, 1, p.border);
    let icon = render_app_icon_rgba(44, &p);
    img.blit_over(&icon, (w - 56) as i32, 7);
    img
}

/// Render WiX `493x312` welcome/exit dialog BMP (Cobalt left panel + white right).
pub fn render_wix_dialog() -> RgbaImage {
    let (w, h) = (493u32, 312u32);
    let p = Palette::light();
    let mut img = RgbaImage::new(w, h, (WHITE, 255));
    let panel_w = 164u32;
    for y in 0..h {
        let t = y as f64 / (h - 1) as f64;
        let col = p.primary.mix(p.primary_pressed, t);
        for x in 0..panel_w {
            img.blend_px(x as i32, y as i32, col, 1.0);
        }
    }
    // Subtle translucent white falling-arc dots on the left panel.
    for i in 0..6 {
        let cx = 28.0 + i as f32 * 20.0;
        let cy = 36.0 + i as f32 * 18.0;
        let r = 3.0 + (i as f32 * 0.7);
        for dy in -12..=12 {
            for dx in -12..=12 {
                let d = ((dx * dx + dy * dy) as f32).sqrt();
                if d <= r {
                    img.blend_px(cx as i32 + dx, cy as i32 + dy, WHITE, 0.22);
                }
            }
        }
    }
    let icon = render_app_icon_rgba(92, &p);
    img.blit_over(&icon, 36, 110);
    fill_rect(&mut img, panel_w as i32, 0, 2, h as i32, p.primary_subtle);
    img
}

// ---------- Minimal pure-Rust PNG / ICO / BMP encoders (zero extra crates) ----------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &x in data {
        a = (a + x as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    let mut crc_in = Vec::with_capacity(4 + body.len());
    crc_in.extend_from_slice(kind);
    crc_in.extend_from_slice(body);
    out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
}

/// Encode `img` as a standard RGBA PNG (zlib stored blocks, zero dependencies).
pub fn encode_png(img: &RgbaImage) -> Vec<u8> {
    let mut raw = Vec::with_capacity((img.height as usize) * (1 + img.width as usize * 4));
    for y in 0..img.height {
        raw.push(0); // filter type: None
        let start = (y * img.width * 4) as usize;
        raw.extend_from_slice(&img.data[start..start + (img.width * 4) as usize]);
    }
    // zlib header (0x78, 0x01) + stored DEFLATE blocks (<= 65535 B each) + Adler32.
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let chunks: Vec<&[u8]> = if raw.is_empty() {
        vec![&[]]
    } else {
        raw.chunks(65_535).collect()
    };
    for (idx, chunk) in chunks.iter().enumerate() {
        let last = idx + 1 == chunks.len();
        zlib.push(if last { 1 } else { 0 });
        let len = chunk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&img.width.to_be_bytes());
    ihdr.extend_from_slice(&img.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    write_chunk(&mut out, b"IHDR", &ihdr);
    write_chunk(&mut out, b"IDAT", &zlib);
    write_chunk(&mut out, b"IEND", &[]);
    out
}

/// Encode a multi-size Windows `.ico` containing PNG frames for each size in `sizes`.
pub fn encode_ico(sizes: &[u32], palette: &Palette) -> Vec<u8> {
    let pngs: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .map(|&s| (s, encode_png(&render_app_icon_rgba(s, palette))))
        .collect();
    let count = pngs.len() as u16;
    let mut out = Vec::new();
    // ICONDIR
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    out.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6u32 + (pngs.len() as u32) * 16;
    for (size, data) in &pngs {
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        out.push(dim); // width
        out.push(dim); // height
        out.push(0); // colour count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &pngs {
        out.extend_from_slice(data);
    }
    out
}

/// Encode `img` as a 24-bit bottom-up Windows BMP (required by WiX UI bitmaps).
pub fn encode_bmp24(img: &RgbaImage) -> Vec<u8> {
    let row_bytes = img.width as usize * 3;
    let stride = (row_bytes + 3) & !3;
    let pixel_bytes = stride * img.height as usize;
    let file_size = 54 + pixel_bytes;
    let mut out = Vec::with_capacity(file_size);
    // BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(img.width as i32).to_le_bytes());
    out.extend_from_slice(&(img.height as i32).to_le_bytes()); // positive = bottom-up
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&24u16.to_le_bytes()); // bpp
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    out.extend_from_slice(&2_835u32.to_le_bytes()); // 72 DPI
    out.extend_from_slice(&2_835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    let pad = stride - row_bytes;
    for y in (0..img.height).rev() {
        let base = (y * img.width * 4) as usize;
        for x in 0..img.width as usize {
            let i = base + x * 4;
            out.push(img.data[i + 2]); // B
            out.push(img.data[i + 1]); // G
            out.push(img.data[i]); // R
        }
        out.extend(std::iter::repeat_n(0u8, pad));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn state_icons_are_distinct_and_readable_at_16_and_32() {
        let light = Palette::light();
        let dark = Palette::dark();
        let hc = Palette::high_contrast_baseline();
        for palette in [light, dark, hc] {
            let mut rendered = Vec::new();
            for st in CompanionState::ALL {
                let i16 = render_state_icon_rgba(st, &palette, 16);
                let i32 = render_state_icon_rgba(st, &palette, 32);
                assert_eq!(i16.data.len(), 16 * 16 * 4);
                assert_eq!(i32.data.len(), 32 * 32 * 4);
                assert!(i16.data.chunks_exact(4).any(|p| p[3] == 255));
                rendered.push(i32.data);
            }
            // Every state icon must differ visually from every other state icon.
            for a in 0..rendered.len() {
                for b in (a + 1)..rendered.len() {
                    assert_ne!(
                        rendered[a], rendered[b],
                        "states {a} and {b} rendered identically in {:?}",
                        palette.scheme
                    );
                }
            }
        }
    }

    #[test]
    fn ico_contains_all_seven_requested_sizes_and_valid_bmps() {
        let sizes = [16u32, 24, 32, 48, 64, 128, 256];
        let ico = encode_ico(&sizes, &Palette::light());
        assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 7);
        let banner = encode_bmp24(&render_wix_banner());
        assert_eq!(&banner[0..2], b"BM");
        assert_eq!(i32::from_le_bytes(banner[18..22].try_into().unwrap()), 493);
        assert_eq!(i32::from_le_bytes(banner[22..26].try_into().unwrap()), 58);
        let dialog = encode_bmp24(&render_wix_dialog());
        assert_eq!(i32::from_le_bytes(dialog[18..22].try_into().unwrap()), 493);
        assert_eq!(i32::from_le_bytes(dialog[22..26].try_into().unwrap()), 312);
    }

    /// Run explicitly (`--ignored`) to regenerate committed brand assets from
    /// the exact same Rust drawing code used by the tray.
    #[test]
    #[ignore]
    fn export_brand_assets() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let docs = root.join("docs");
        let assets = root.join("clients/windows/packaging/assets");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(
            docs.join("windowsfall-tray-contact-sheet.png"),
            encode_png(&render_contact_sheet()),
        )
        .unwrap();
        let sizes = [16u32, 24, 32, 48, 64, 128, 256];
        std::fs::write(assets.join("windowsfall.ico"), encode_ico(&sizes, &Palette::light())).unwrap();
        std::fs::write(assets.join("banner.bmp"), encode_bmp24(&render_wix_banner())).unwrap();
        std::fs::write(assets.join("dialog.bmp"), encode_bmp24(&render_wix_dialog())).unwrap();
    }
}
