//! Pure-Rust monochrome keystroke HUD pill rasterizer with an embedded 5x7 bitmap font.
//!
//! Rasterizes a centered dark translucent rounded pill (`#131519` @ 88% alpha), a 1px hairline
//! border (`rgba(255, 255, 255, 0.14)`), a subtle ambient drop shadow, and crisp `#F3F4F6`
//! monospace glyphs into a reusable `512x80` premultiplied RGBA8 buffer.

pub const HUD_TEX_WIDTH: u32 = 512;
pub const HUD_TEX_HEIGHT: u32 = 80;
pub const HUD_TEX_BYTES: usize = (HUD_TEX_WIDTH as usize) * (HUD_TEX_HEIGHT as usize) * 4;

const GLYPH_W: u32 = 5;
const GLYPH_H: u32 = 7;

// Pill palette (linear-ready sRGB normalized floats)
const PILL_BG_RGB: [f32; 3] = [19.0 / 255.0, 21.0 / 255.0, 25.0 / 255.0]; // #131519
const PILL_BG_ALPHA: f32 = 0.88;
const BORDER_ALPHA: f32 = 0.14; // rgba(255, 255, 255, 0.14)
const TEXT_RGB: [f32; 3] = [243.0 / 255.0, 244.0 / 255.0, 246.0 / 255.0]; // #F3F4F6
const SHADOW_RGB: [f32; 3] = [0.012, 0.016, 0.026];

/// Rasterizes `label` into `out_rgba` (resized/cleared to `HUD_TEX_BYTES`) as premultiplied RGBA8.
///
/// Returns `true` if a visible pill was rasterized, or `false` if `label` was empty/whitespace.
pub fn rasterize_keystroke_pill(label: &str, out_rgba: &mut Vec<u8>) -> bool {
    out_rgba.clear();
    out_rgba.resize(HUD_TEX_BYTES, 0);

    let trimmed = label.trim();
    if trimmed.is_empty() {
        return false;
    }

    let chars: Vec<char> = trimmed.chars().collect();
    let max_pill_w = HUD_TEX_WIDTH - 24;

    // Choose 3x pixel scale for crisp legibility on typical shortcuts, dropping to 2x for long strings.
    let (scale, pad_x, pill_h, char_gap, space_adv) = {
        let w3 = measure_text_width(&chars, 3, 4, 10);
        if w3 + 52 <= max_pill_w {
            (3_u32, 26_u32, 48_u32, 4_u32, 10_u32)
        } else {
            (2_u32, 20_u32, 38_u32, 3_u32, 7_u32)
        }
    };

    // Fit characters within max pill width, truncating cleanly with "..." if extremely long.
    let max_text_w = max_pill_w.saturating_sub(pad_x * 2);
    let fitted = fit_chars(&chars, max_text_w, scale, char_gap, space_adv);
    let text_w = measure_text_width(&fitted, scale, char_gap, space_adv);
    let pill_w = (text_w + pad_x * 2).clamp(64, max_pill_w);

    let cx = HUD_TEX_WIDTH as f32 * 0.5;
    let cy = HUD_TEX_HEIGHT as f32 * 0.5;
    let half_w = pill_w as f32 * 0.5;
    let half_h = pill_h as f32 * 0.5;
    let corner_r = half_h; // Full capsule pill

    // Pass 1: analytical anti-aliased rounded pill + soft ambient shadow + 1px hairline border.
    for y in 0..HUD_TEX_HEIGHT {
        let py = y as f32 + 0.5 - cy;
        for x in 0..HUD_TEX_WIDTH {
            let px = x as f32 + 0.5 - cx;

            let d = sd_rounded_box(px, py, half_w, half_h, corner_r);
            let d_shadow = sd_rounded_box(px, py - 2.5, half_w, half_h, corner_r);

            // Early skip for fully transparent pixels outside shadow footprint.
            if d > 1.5 && d_shadow > 12.0 {
                continue;
            }

            // Soft outer drop shadow (premultiplied)
            let mut pr = 0.0_f32;
            let mut pg = 0.0_f32;
            let mut pb = 0.0_f32;
            let mut pa = 0.0_f32;

            if d_shadow < 12.0 {
                let st = (1.0 - ((d_shadow + 1.0) / 13.0).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                let sa = st * st * 0.34;
                pr = SHADOW_RGB[0] * sa;
                pg = SHADOW_RGB[1] * sa;
                pb = SHADOW_RGB[2] * sa;
                pa = sa;
            }

            // Dark translucent pill fill (#131519 @ 88% alpha)
            let fill_cov = 1.0 - smoothstep(-0.5, 0.5, d);
            if fill_cov > 0.0 {
                let fa = PILL_BG_ALPHA * fill_cov;
                (pr, pg, pb, pa) = blend_premul_over(
                    PILL_BG_RGB[0] * fa,
                    PILL_BG_RGB[1] * fa,
                    PILL_BG_RGB[2] * fa,
                    fa,
                    pr,
                    pg,
                    pb,
                    pa,
                );
            }

            // Crisp 1px inset hairline border (rgba(255, 255, 255, 0.14))
            let border_cov = smoothstep(-1.5, -0.5, d) * (1.0 - smoothstep(-0.2, 0.5, d));
            if border_cov > 0.0 {
                let ba = BORDER_ALPHA * border_cov;
                (pr, pg, pb, pa) = blend_premul_over(ba, ba, ba, ba, pr, pg, pb, pa);
            }

            let idx = ((y * HUD_TEX_WIDTH + x) * 4) as usize;
            out_rgba[idx] = to_u8(pr);
            out_rgba[idx + 1] = to_u8(pg);
            out_rgba[idx + 2] = to_u8(pb);
            out_rgba[idx + 3] = to_u8(pa);
        }
    }

    // Pass 2: crisp #F3F4F6 pixel-grid bitmap glyphs centered inside the pill.
    let glyph_px_w = GLYPH_W * scale;
    let glyph_px_h = GLYPH_H * scale;
    let mut cursor_x = ((HUD_TEX_WIDTH - text_w) / 2) as i32;
    let origin_y = ((HUD_TEX_HEIGHT - glyph_px_h) / 2) as i32;

    let text_r = to_u8(TEXT_RGB[0]);
    let text_g = to_u8(TEXT_RGB[1]);
    let text_b = to_u8(TEXT_RGB[2]);

    for (idx, &ch) in fitted.iter().enumerate() {
        if ch == ' ' {
            cursor_x += space_adv as i32;
            continue;
        }

        let bitmap = glyph_5x7(ch);
        for (row, &bits) in bitmap.iter().enumerate() {
            for col in 0..GLYPH_W {
                if (bits & (1_u8 << (GLYPH_W - 1 - col))) == 0 {
                    continue;
                }
                let bx = cursor_x + (col * scale) as i32;
                let by = origin_y + (row as u32 * scale) as i32;
                for sy in 0..scale {
                    let py = by + sy as i32;
                    if py < 0 || py >= HUD_TEX_HEIGHT as i32 {
                        continue;
                    }
                    for sx in 0..scale {
                        let px = bx + sx as i32;
                        if px < 0 || px >= HUD_TEX_WIDTH as i32 {
                            continue;
                        }
                        let off = ((py as u32 * HUD_TEX_WIDTH + px as u32) * 4) as usize;
                        out_rgba[off] = text_r;
                        out_rgba[off + 1] = text_g;
                        out_rgba[off + 2] = text_b;
                        out_rgba[off + 3] = 255;
                    }
                }
            }
        }

        cursor_x += glyph_px_w as i32;
        if idx + 1 < fitted.len() && fitted[idx + 1] != ' ' {
            cursor_x += char_gap as i32;
        }
    }

    true
}

fn measure_text_width(chars: &[char], scale: u32, char_gap: u32, space_adv: u32) -> u32 {
    if chars.is_empty() {
        return 0;
    }
    let glyph_px_w = GLYPH_W * scale;
    let mut width = 0_u32;
    for (idx, &ch) in chars.iter().enumerate() {
        if ch == ' ' {
            width += space_adv;
        } else {
            width += glyph_px_w;
            if idx + 1 < chars.len() && chars[idx + 1] != ' ' {
                width += char_gap;
            }
        }
    }
    width
}

fn fit_chars(
    chars: &[char],
    max_width: u32,
    scale: u32,
    char_gap: u32,
    space_adv: u32,
) -> Vec<char> {
    if measure_text_width(chars, scale, char_gap, space_adv) <= max_width {
        return chars.to_vec();
    }
    let mut out = Vec::with_capacity(chars.len());
    let ellipsis = ['.', '.', '.'];
    for &ch in chars {
        out.push(ch);
        let mut candidate = out.clone();
        candidate.extend_from_slice(&ellipsis);
        if measure_text_width(&candidate, scale, char_gap, space_adv) > max_width {
            out.pop();
            break;
        }
    }
    out.extend_from_slice(&ellipsis);
    out
}

fn sd_rounded_box(px: f32, py: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
    let r = radius.max(0.0).min(half_w.min(half_h));
    let qx = px.abs() - half_w + r;
    let qy = py.abs() - half_h + r;
    let out_dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    qx.max(qy).min(0.0) + out_dist - r
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = (edge1 - edge0).max(1e-6);
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[allow(clippy::too_many_arguments)]
fn blend_premul_over(
    sr: f32,
    sg: f32,
    sb: f32,
    sa: f32,
    dr: f32,
    dg: f32,
    db: f32,
    da: f32,
) -> (f32, f32, f32, f32) {
    let inv = 1.0 - sa;
    (sr + dr * inv, sg + dg * inv, sb + db * inv, sa + da * inv)
}

fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Embedded crisp 5x7 monochrome bitmap font (low 5 bits per row, MSB = leftmost pixel).
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        // Uppercase A-Z
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],

        // Lowercase a-z
        'a' => [0x00, 0x00, 0x0E, 0x01, 0x0F, 0x11, 0x0F],
        'b' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x1E],
        'c' => [0x00, 0x00, 0x0E, 0x10, 0x10, 0x11, 0x0E],
        'd' => [0x01, 0x01, 0x0F, 0x11, 0x11, 0x11, 0x0F],
        'e' => [0x00, 0x00, 0x0E, 0x11, 0x1F, 0x10, 0x0E],
        'f' => [0x06, 0x08, 0x1E, 0x08, 0x08, 0x08, 0x08],
        'g' => [0x00, 0x0F, 0x11, 0x11, 0x0F, 0x01, 0x0E],
        'h' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x11],
        'i' => [0x04, 0x00, 0x0C, 0x04, 0x04, 0x04, 0x0E],
        'j' => [0x02, 0x00, 0x06, 0x02, 0x02, 0x12, 0x0C],
        'k' => [0x10, 0x10, 0x12, 0x14, 0x18, 0x14, 0x12],
        'l' => [0x0C, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'm' => [0x00, 0x00, 0x1A, 0x15, 0x15, 0x11, 0x11],
        'n' => [0x00, 0x00, 0x1E, 0x11, 0x11, 0x11, 0x11],
        'o' => [0x00, 0x00, 0x0E, 0x11, 0x11, 0x11, 0x0E],
        'p' => [0x00, 0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10],
        'q' => [0x00, 0x0F, 0x11, 0x11, 0x0F, 0x01, 0x01],
        'r' => [0x00, 0x00, 0x16, 0x19, 0x10, 0x10, 0x10],
        's' => [0x00, 0x00, 0x0F, 0x10, 0x0E, 0x01, 0x1E],
        't' => [0x04, 0x04, 0x1F, 0x04, 0x04, 0x05, 0x02],
        'u' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x13, 0x0D],
        'v' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'w' => [0x00, 0x00, 0x11, 0x11, 0x15, 0x15, 0x0A],
        'x' => [0x00, 0x00, 0x11, 0x0A, 0x04, 0x0A, 0x11],
        'y' => [0x00, 0x11, 0x11, 0x0F, 0x01, 0x11, 0x0E],
        'z' => [0x00, 0x00, 0x1F, 0x02, 0x04, 0x08, 0x1F],

        // Digits 0-9
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],

        // Punctuation & shortcut symbols
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        '/' => [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10],
        '\\' => [0x10, 0x10, 0x08, 0x04, 0x02, 0x01, 0x01],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        ';' => [0x00, 0x0C, 0x0C, 0x00, 0x04, 0x04, 0x08],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '?' => [0x0E, 0x11, 0x01, 0x06, 0x04, 0x00, 0x04],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        ']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        '{' => [0x06, 0x04, 0x04, 0x08, 0x04, 0x04, 0x06],
        '}' => [0x0C, 0x04, 0x04, 0x02, 0x04, 0x04, 0x0C],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        '*' => [0x00, 0x15, 0x0E, 0x1F, 0x0E, 0x15, 0x00],
        '#' => [0x0A, 0x0A, 0x1F, 0x0A, 0x1F, 0x0A, 0x0A],
        '@' => [0x0E, 0x11, 0x17, 0x15, 0x17, 0x10, 0x0E],
        '$' => [0x04, 0x0F, 0x14, 0x0E, 0x05, 0x1E, 0x04],
        '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
        '^' => [0x04, 0x0A, 0x11, 0x00, 0x00, 0x00, 0x00],
        '&' => [0x0C, 0x12, 0x14, 0x08, 0x15, 0x12, 0x0D],
        '\'' => [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00],
        '"' => [0x0A, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00],
        '`' => [0x08, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00],
        '~' => [0x00, 0x00, 0x08, 0x15, 0x02, 0x00, 0x00],
        '|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],

        // Common keycap arrows & symbols
        '↑' => [0x04, 0x0E, 0x15, 0x04, 0x04, 0x04, 0x04],
        '↓' => [0x04, 0x04, 0x04, 0x04, 0x15, 0x0E, 0x04],
        '←' => [0x00, 0x04, 0x08, 0x1F, 0x08, 0x04, 0x00],
        '→' => [0x00, 0x04, 0x02, 0x1F, 0x02, 0x04, 0x00],
        '⇧' => [0x04, 0x0E, 0x1F, 0x0A, 0x0A, 0x0E, 0x00],
        '⌘' => [0x1B, 0x1B, 0x0E, 0x0A, 0x0E, 0x1B, 0x1B],
        '⏎' | '↵' => [0x01, 0x01, 0x05, 0x09, 0x1F, 0x08, 0x04],
        '⌫' => [0x00, 0x07, 0x0D, 0x1F, 0x0D, 0x07, 0x00],

        // Fallback box for unsupported glyphs
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F],
    }
}
