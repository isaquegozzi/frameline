// Frameline unified single-pass studio compositor (WYSIWYG preview & export).
//
// Layers (back-to-front):
//   1. Studio backdrop (3-stop angled gradient + key light, solid, or blurred wallpaper + IGN dither)
//   2. Analytical soft drop shadow (Evan Wallace erf-based Gaussian rounded-rect shadow)
//   3. Padded rounded screen frame + virtual camera + directional/radial motion blur + 1px inset border
//   4. Click ripple ring (eased expanding anti-aliased radial ring)
//   5. Crisp HiDPI vector cursor overlay (StudioCrisp, HighContrast, MinimalDot)
//   6. Minimal monochrome keystroke pill HUD overlay (bottom-center)

struct StudioUniforms {
    // (output_w, output_h, src_w, src_h)
    canvas_and_src: vec4<f32>,
    // (x0, y0, width, height) in output pixels
    frame_rect: vec4<f32>,
    // (corner_radius_px, shadow_opacity, shadow_blur_px, shadow_offset_y_px)
    frame_style: vec4<f32>,
    // (inset_border_opacity, bg_angle_rad, bg_mode [0=gradient, 1=solid, 2=wallpaper], wallpaper_blur_px)
    border_and_bg: vec4<f32>,
    // Studio gradient stops (or solid color in bg_stop_a)
    bg_stop_a: vec4<f32>,
    bg_stop_b: vec4<f32>,
    bg_stop_c: vec4<f32>,
    // Camera states: (center_x, center_y, view_w, view_h)
    cam_current: vec4<f32>,
    cam_prev: vec4<f32>,
    cam_next: vec4<f32>,
    // (enabled, sample_count, velocity_threshold, shutter_angle)
    motion_blur: vec4<f32>,
    // (cursor_x, cursor_y, cursor_scale, cursor_opacity)
    cursor_pos_scale: vec4<f32>,
    // (tilt_rad, style_id [0=StudioCrisp, 1=HighContrast, 2=MinimalDot], res_scale, reserved)
    cursor_params: vec4<f32>,
    // (click_x, click_y, ripple_progress, ripple_enabled)
    click_ripple: vec4<f32>,
    // (wallpaper_w, wallpaper_h, reserved, reserved)
    wallpaper_params: vec4<f32>,
    // (hud_x0, hud_y0, hud_w, hud_h) in output pixels
    hud_rect: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: StudioUniforms;

@group(0) @binding(1)
var src_tex: texture_2d<f32>;

@group(0) @binding(2)
var src_sampler: sampler;

@group(0) @binding(3)
var wallpaper_tex: texture_2d<f32>;

@group(0) @binding(4)
var wallpaper_sampler: sampler;

@group(0) @binding(5)
var hud_tex: texture_2d<f32>;

@group(0) @binding(6)
var hud_sampler: sampler;

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOut {
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32(vid >> 1u) * 4 - 1);
    var out: VertexOut;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

// -----------------------------------------------------------------------------
// Noise & Analytical Math Helpers
// -----------------------------------------------------------------------------

fn ign_dither(px: vec2<f32>) -> f32 {
    let magic = vec3<f32>(0.06711056, 0.00583715, 52.9829189);
    let n = fract(magic.z * fract(dot(px, magic.xy)));
    return (n - 0.5) / 255.0;
}

fn erf_vec4(x: vec4<f32>) -> vec4<f32> {
    let s = sign(x);
    let a = min(abs(x), vec4<f32>(10.0));
    var y = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    y = y * y;
    return s - s / (y * y);
}

fn sd_rounded_box(p: vec2<f32>, half_size: vec2<f32>, r: f32) -> f32 {
    let radius = min(max(r, 0.0), min(half_size.x, half_size.y));
    let q = abs(p) - half_size + vec2<f32>(radius, radius);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0, 0.0))) - radius;
}

// Evan Wallace analytical 1D Gaussian integral along X for a rounded rectangle slice at y.
fn rounded_box_shadow_x(x: f32, y: f32, sigma: f32, corner: f32, half_size: vec2<f32>) -> f32 {
    let delta = min(half_size.y - corner - abs(y), 0.0);
    let curved = half_size.x - corner + sqrt(max(0.0, corner * corner - delta * delta));
    let k = 0.70710678118 / sigma;
    let integral = 0.5 + 0.5 * erf_vec4(vec4<f32>(x + curved, x - curved, 0.0, 0.0) * k);
    return integral.x - integral.y;
}

// Single-pass O(1) analytical Gaussian drop shadow for a rounded rectangle.
fn rounded_box_shadow(p: vec2<f32>, half_size: vec2<f32>, sigma: f32, corner: f32) -> f32 {
    let r = min(max(corner, 0.0), min(half_size.x, half_size.y));
    let s = max(sigma, 0.5);
    let low = p.y - half_size.y;
    let high = p.y + half_size.y;
    let start = clamp(-3.0 * s, low, high);
    let end = clamp(3.0 * s, low, high);
    let span = end - start;
    if (span <= 1e-5) {
        return 0.0;
    }

    let step = span / 6.0;
    var y = start + step * 0.5;
    var value = 0.0;
    let inv_sqrt_2pi_s = 0.3989422804 / s;
    let inv_2s2 = 0.5 / (s * s);
    for (var i = 0; i < 6; i = i + 1) {
        let weight = exp(-y * y * inv_2s2) * inv_sqrt_2pi_s;
        value += rounded_box_shadow_x(p.x, p.y - y, s, r, half_size) * weight;
        y += step;
    }
    return clamp(value * step, 0.0, 1.0);
}

// -----------------------------------------------------------------------------
// Layer 1: Studio Backdrop
// -----------------------------------------------------------------------------

fn eval_wallpaper_backdrop(uv: vec2<f32>, canvas_size: vec2<f32>) -> vec3<f32> {
    let wp_size = max(u.wallpaper_params.xy, vec2<f32>(1.0, 1.0));
    let canvas_ar = canvas_size.x / max(canvas_size.y, 1.0);
    let wp_ar = wp_size.x / wp_size.y;

    // Aspect-preserving cover UV centered on the wallpaper texture.
    var uv_scale = vec2<f32>(1.0, 1.0);
    if (canvas_ar > wp_ar) {
        uv_scale.y = wp_ar / canvas_ar;
    } else {
        uv_scale.x = canvas_ar / wp_ar;
    }

    let cover_uv = (uv - vec2<f32>(0.5, 0.5)) * uv_scale + vec2<f32>(0.5, 0.5);
    let blur_px = max(u.border_and_bg.w, 0.0);
    if (blur_px <= 0.05) {
        return textureSampleLevel(
            wallpaper_tex,
            wallpaper_sampler,
            clamp(cover_uv, vec2<f32>(0.0), vec2<f32>(1.0)),
            0.0,
        ).rgb;
    }

    // Exact isotropic output-pixel-to-cover-UV conversion for circular disk Gaussian blur.
    let radius_uv = (uv_scale / max(canvas_size, vec2<f32>(1.0, 1.0))) * blur_px;

    // 13-tap dual-ring golden-angle disk Gaussian blur (1 center + 4 inner + 8 outer).
    var accum = textureSampleLevel(
        wallpaper_tex,
        wallpaper_sampler,
        clamp(cover_uv, vec2<f32>(0.0), vec2<f32>(1.0)),
        0.0,
    ).rgb;
    var weight_sum = 1.0;

    let golden_angle = 2.39996323;
    let inner_r = 0.46;
    let inner_w = 0.72;
    for (var i = 0; i < 4; i = i + 1) {
        let a = golden_angle + f32(i) * 1.57079633;
        let off = vec2<f32>(cos(a), sin(a)) * inner_r * radius_uv;
        let tap_uv = clamp(cover_uv + off, vec2<f32>(0.0), vec2<f32>(1.0));
        accum += textureSampleLevel(wallpaper_tex, wallpaper_sampler, tap_uv, 0.0).rgb * inner_w;
        weight_sum += inner_w;
    }

    let outer_w = 0.24;
    let outer_offset = golden_angle + 0.39269908;
    for (var j = 0; j < 8; j = j + 1) {
        let a = outer_offset + f32(j) * 0.78539816;
        let off = vec2<f32>(cos(a), sin(a)) * radius_uv;
        let tap_uv = clamp(cover_uv + off, vec2<f32>(0.0), vec2<f32>(1.0));
        accum += textureSampleLevel(wallpaper_tex, wallpaper_sampler, tap_uv, 0.0).rgb * outer_w;
        weight_sum += outer_w;
    }

    return accum / weight_sum;
}

fn eval_backdrop(uv: vec2<f32>, canvas_size: vec2<f32>, frag_px: vec2<f32>) -> vec3<f32> {
    var rgb: vec3<f32>;
    if (u.border_and_bg.z > 1.5) {
        rgb = eval_wallpaper_backdrop(uv, canvas_size);
    } else if (u.border_and_bg.z > 0.5) {
        rgb = u.bg_stop_a.rgb;
    } else {
        let angle = u.border_and_bg.y;
        let dir = vec2<f32>(cos(angle), sin(angle));
        let centered = uv - vec2<f32>(0.5, 0.5);
        let t = clamp(dot(centered, dir) + 0.5, 0.0, 1.0);

        var grad: vec3<f32>;
        if (t < 0.5) {
            grad = mix(u.bg_stop_a.rgb, u.bg_stop_b.rgb, smoothstep(0.0, 0.5, t));
        } else {
            grad = mix(u.bg_stop_b.rgb, u.bg_stop_c.rgb, smoothstep(0.5, 1.0, t));
        }

        // Subtle soft upper-left studio key-light radial glow
        let aspect = canvas_size.x / max(canvas_size.y, 1.0);
        let glow_delta = (uv - vec2<f32>(0.24, 0.18)) * vec2<f32>(aspect, 1.0);
        let glow = exp(-dot(glow_delta, glow_delta) * 2.2) * 0.15;
        let glow_tint = mix(u.bg_stop_b.rgb, vec3<f32>(1.0, 1.0, 1.0), 0.16);
        rgb = mix(grad, glow_tint, glow);
    }

    // Subtle 1/255 interleaved gradient noise dither removes 8-bit banding
    return clamp(rgb + vec3<f32>(ign_dither(frag_px)), vec3<f32>(0.0), vec3<f32>(1.0));
}

// -----------------------------------------------------------------------------
// Layer 3: Virtual Camera + Directional / Radial Zoom Motion Blur
// -----------------------------------------------------------------------------

fn eval_camera_uv(q: vec2<f32>, cam: vec4<f32>) -> vec2<f32> {
    return cam.xy + (q - vec2<f32>(0.5, 0.5)) * cam.zw;
}

fn source_uv_to_output_px(
    src_uv: vec2<f32>,
    cam: vec4<f32>,
    frame_origin: vec2<f32>,
    frame_size: vec2<f32>,
) -> vec2<f32> {
    let q = vec2<f32>(0.5, 0.5) + (src_uv - cam.xy) / max(cam.zw, vec2<f32>(1e-5, 1e-5));
    return frame_origin + q * frame_size;
}

fn sample_screen_content(q: vec2<f32>) -> vec3<f32> {
    let uv_cur = clamp(eval_camera_uv(q, u.cam_current), vec2<f32>(0.0), vec2<f32>(1.0));
    if (u.motion_blur.x <= 0.5) {
        return textureSampleLevel(src_tex, src_sampler, uv_cur, 0.0).rgb;
    }

    let uv_prev = eval_camera_uv(q, u.cam_prev);
    let uv_next = eval_camera_uv(q, u.cam_next);
    let delta = uv_next - uv_prev;
    let speed = length(delta);
    let thresh = u.motion_blur.z;

    // Stationary camera -> single crisp bilinear tap (zero softness on static text)
    if (speed <= thresh) {
        return textureSampleLevel(src_tex, src_sampler, uv_cur, 0.0).rgb;
    }

    // Smoothly ramp in motion blur above threshold and cap extreme streak length
    let max_streak = 0.22;
    let capped_delta = select(delta, delta * (max_streak / speed), speed > max_streak);
    let ramp = smoothstep(thresh, thresh * 2.5, speed);
    let effective_delta = capped_delta * ramp;

    let count = clamp(i32(round(u.motion_blur.y)), 2, 32);
    let inv_denom = 1.0 / max(f32(count - 1), 1.0);
    var accum = vec3<f32>(0.0);
    var weight_sum = 0.0;

    for (var i = 0; i < count; i = i + 1) {
        let s = f32(i) * inv_denom - 0.5;
        // Symmetric triangular tent weight peaking at shutter center
        let w = 1.0 - abs(s) * 1.6;
        let tap_uv = clamp(uv_cur + effective_delta * s, vec2<f32>(0.0), vec2<f32>(1.0));
        accum += textureSampleLevel(src_tex, src_sampler, tap_uv, 0.0).rgb * w;
        weight_sum += w;
    }

    return accum / max(weight_sum, 1e-5);
}

// -----------------------------------------------------------------------------
// Layer 4 & 5: Exact 2D Polygon Vector Cursor SDF & Click Ripple
// -----------------------------------------------------------------------------

// Classic macOS / Studio arrow silhouette with sharp pointer tip at (0, 0).
fn sd_cursor_arrow(p: vec2<f32>) -> f32 {
    var v = array<vec2<f32>, 7>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(0.0, 18.2),
        vec2<f32>(4.6, 14.0),
        vec2<f32>(8.1, 21.6),
        vec2<f32>(10.9, 20.3),
        vec2<f32>(7.4, 12.8),
        vec2<f32>(13.4, 12.6),
    );
    var d = dot(p - v[0], p - v[0]);
    var s = 1.0;
    var j = 6;
    for (var i = 0; i < 7; i = i + 1) {
        let e = v[j] - v[i];
        let w = p - v[i];
        let b = w - e * clamp(dot(w, e) / max(dot(e, e), 1e-6), 0.0, 1.0);
        d = min(d, dot(b, b));
        let cond_a = p.y >= v[i].y;
        let cond_b = p.y < v[j].y;
        let cond_c = e.x * w.y > e.y * w.x;
        if ((cond_a && cond_b && cond_c) || (!cond_a && !cond_b && !cond_c)) {
            s = -s;
        }
        j = i;
    }
    return s * sqrt(d);
}

fn rotate_2d(p: vec2<f32>, angle: f32) -> vec2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

fn composite_click_ripple(
    base_rgb: vec3<f32>,
    frag_px: vec2<f32>,
    frame_origin: vec2<f32>,
    frame_size: vec2<f32>,
    frame_alpha: f32,
) -> vec3<f32> {
    if (u.click_ripple.w <= 0.5 || u.click_ripple.z <= 0.0 || frame_alpha <= 0.001) {
        return base_rgb;
    }

    let progress = clamp(u.click_ripple.z, 0.0, 1.0);
    let inv_p = 1.0 - progress;
    let ease_out = 1.0 - inv_p * inv_p * inv_p;

    let res_scale = max(u.cursor_params.z, 0.4);
    let cursor_scale = max(u.cursor_pos_scale.z, 0.25);
    let scale_px = cursor_scale * res_scale;

    let click_px = source_uv_to_output_px(u.click_ripple.xy, u.cam_current, frame_origin, frame_size);
    let dist = length(frag_px - click_px);
    let radius = mix(6.0, 28.0, ease_out) * scale_px;
    let half_stroke = mix(2.0, 1.0, ease_out) * max(res_scale, 0.75);

    let d_ring = abs(dist - radius);
    let ring_cov = 1.0 - smoothstep(half_stroke - 0.55, half_stroke + 0.55, d_ring);
    let fade_in = smoothstep(0.0, 0.08, progress);
    let fade_out = inv_p * inv_p;
    let ring_alpha = clamp(ring_cov * 0.60 * fade_in * fade_out * frame_alpha, 0.0, 1.0);

    // Subtle soft inner glow fill inside the ring during early expansion
    let fill_cov = 1.0 - smoothstep(radius - 1.0, radius + 1.0, dist);
    let fill_alpha = clamp(fill_cov * 0.10 * fade_in * fade_out * frame_alpha, 0.0, 1.0);

    var out_rgb = mix(base_rgb, vec3<f32>(1.0, 1.0, 1.0), fill_alpha);
    out_rgb = mix(out_rgb, vec3<f32>(1.0, 1.0, 1.0), ring_alpha);
    return out_rgb;
}

fn composite_cursor(
    base_rgb: vec3<f32>,
    frag_px: vec2<f32>,
    frame_origin: vec2<f32>,
    frame_size: vec2<f32>,
    frame_alpha: f32,
) -> vec3<f32> {
    let opacity = u.cursor_pos_scale.w;
    if (opacity <= 0.001 || frame_alpha <= 0.001) {
        return base_rgb;
    }

    let cursor_px = source_uv_to_output_px(u.cursor_pos_scale.xy, u.cam_current, frame_origin, frame_size);
    let rel_px = frag_px - cursor_px;

    let res_scale = max(u.cursor_params.z, 0.4);
    let scale_px = max(u.cursor_pos_scale.z * res_scale, 0.35);

    // Fast bounding check before running polygon SDF
    let max_extent = 42.0 * scale_px;
    if (abs(rel_px.x) > max_extent || abs(rel_px.y) > max_extent) {
        return base_rgb;
    }

    let style_id = i32(round(u.cursor_params.y));
    let eff_opacity = opacity * frame_alpha;
    var color = base_rgb;

    if (style_id == 2) {
        // MinimalDot: crisp frosted studio dot with clean white ring + soft shadow
        let dot_r = 6.8 * scale_px;
        let outline_w = clamp(1.7 * res_scale, 1.3, 3.2);
        let shadow_offset = vec2<f32>(0.8, 2.2) * res_scale;
        let d_shadow = length(rel_px - shadow_offset) - (dot_r + outline_w);
        let shadow_blur = max(4.0 * res_scale, 2.5);
        let st = clamp(1.0 - (d_shadow + 1.0) / (shadow_blur * 2.2), 0.0, 1.0);
        let shadow_a = st * st * 0.36 * eff_opacity;
        color = mix(color, vec3<f32>(0.01, 0.015, 0.025), shadow_a);

        let d_px = length(rel_px) - dot_r;
        let outer_cov = 1.0 - smoothstep(outline_w - 0.55, outline_w + 0.55, d_px);
        let inner_cov = 1.0 - smoothstep(-0.7, 0.3, d_px);
        let dot_rgb = mix(vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(0.0706, 0.0784, 0.0941), inner_cov * 0.85);
        color = mix(color, dot_rgb, outer_cov * eff_opacity);
        return color;
    }

    // StudioCrisp (0) and HighContrast (1): exact 2D polygon arrow SDF
    let tilt = u.cursor_params.x;
    let rot_px = rotate_2d(rel_px, -tilt);
    let d_px = sd_cursor_arrow(rot_px / scale_px) * scale_px;

    let outline_w = clamp(1.7 * res_scale, 1.4, 3.4);
    let shadow_offset = vec2<f32>(1.0, 2.6) * res_scale;
    let rot_shadow = rotate_2d(rel_px - shadow_offset, -tilt);
    let d_shadow = sd_cursor_arrow(rot_shadow / scale_px) * scale_px;

    let shadow_blur = max(3.6 * res_scale, 2.2);
    let st = clamp(1.0 - (d_shadow - outline_w * 0.25) / (shadow_blur * 2.4), 0.0, 1.0);
    let shadow_a = st * st * 0.40 * eff_opacity;
    color = mix(color, vec3<f32>(0.01, 0.015, 0.025), shadow_a);

    if (style_id == 1) {
        // HighContrast: crisp pure white fill + bold dark outline + subtle outer white halo
        let dark_w = outline_w * 1.15;
        let halo_w = dark_w + clamp(1.0 * res_scale, 0.8, 1.8);
        let halo_cov = 1.0 - smoothstep(halo_w - 0.55, halo_w + 0.55, d_px);
        let dark_cov = 1.0 - smoothstep(dark_w - 0.55, dark_w + 0.55, d_px);
        let fill_cov = 1.0 - smoothstep(-0.6, 0.4, d_px);

        var arrow_rgb = vec3<f32>(1.0, 1.0, 1.0);
        arrow_rgb = mix(arrow_rgb, vec3<f32>(0.05, 0.06, 0.08), dark_cov);
        arrow_rgb = mix(arrow_rgb, vec3<f32>(1.0, 1.0, 1.0), fill_cov);
        color = mix(color, arrow_rgb, halo_cov * eff_opacity);
    } else {
        // StudioCrisp: crisp ~1.7px pure white outline + deep #121418 interior fill
        let outer_cov = 1.0 - smoothstep(outline_w - 0.55, outline_w + 0.55, d_px);
        let inner_cov = 1.0 - smoothstep(-0.8, 0.2, d_px);
        let fill_rgb = vec3<f32>(0.0706, 0.0784, 0.0941);
        let outline_rgb = vec3<f32>(1.0, 1.0, 1.0);
        let arrow_rgb = mix(outline_rgb, fill_rgb, inner_cov);
        color = mix(color, arrow_rgb, outer_cov * eff_opacity);
    }

    return color;
}

// -----------------------------------------------------------------------------
// Layer 6: Minimal Monochrome Keystroke Pill HUD Overlay (premultiplied RGBA)
// -----------------------------------------------------------------------------

fn composite_keystroke_hud(base_rgb: vec3<f32>, frag_px: vec2<f32>) -> vec3<f32> {
    let hud_size = u.hud_rect.zw;
    if (hud_size.x <= 0.5 || hud_size.y <= 0.5) {
        return base_rgb;
    }
    let hud_uv = (frag_px - u.hud_rect.xy) / hud_size;
    if (hud_uv.x < 0.0 || hud_uv.x > 1.0 || hud_uv.y < 0.0 || hud_uv.y > 1.0) {
        return base_rgb;
    }
    let hud = textureSampleLevel(hud_tex, hud_sampler, hud_uv, 0.0);
    return hud.rgb + base_rgb * (1.0 - hud.a);
}

// -----------------------------------------------------------------------------
// Unified Fragment Entry Point
// -----------------------------------------------------------------------------

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let canvas_size = max(u.canvas_and_src.xy, vec2<f32>(1.0, 1.0));
    let frag_px = in.pos.xy;
    let uv = frag_px / canvas_size;

    // Layer 1: Studio backdrop
    var color = eval_backdrop(uv, canvas_size, frag_px);

    // Inner screen frame geometry
    let frame_origin = u.frame_rect.xy;
    let frame_size = max(u.frame_rect.zw, vec2<f32>(1.0, 1.0));
    let frame_half = frame_size * 0.5;
    let frame_center = frame_origin + frame_half;
    let p_frame = frag_px - frame_center;

    let corner_radius = u.frame_style.x;
    let shadow_opacity = clamp(u.frame_style.y, 0.0, 1.0);
    let shadow_blur = max(u.frame_style.z, 0.0);
    let shadow_offset_y = u.frame_style.w;

    // Layer 2: Analytical soft drop shadow (key + subtle ambient contact shadow)
    if (shadow_opacity > 0.001 && shadow_blur > 0.001) {
        let key_sigma = max(shadow_blur * 0.5, 1.0);
        let p_key = p_frame - vec2<f32>(0.0, shadow_offset_y);
        let key_shadow = rounded_box_shadow(p_key, frame_half, key_sigma, corner_radius);

        let contact_sigma = max(shadow_blur * 0.14, 1.5);
        let p_contact = p_frame - vec2<f32>(0.0, shadow_offset_y * 0.25);
        let contact_shadow = rounded_box_shadow(p_contact, frame_half, contact_sigma, corner_radius);

        let combined_shadow = clamp(
            key_shadow * shadow_opacity + contact_shadow * shadow_opacity * 0.30 * (1.0 - key_shadow * shadow_opacity),
            0.0,
            0.95,
        );
        let shadow_tint = vec3<f32>(0.012, 0.016, 0.026);
        color = mix(color, shadow_tint, combined_shadow);
    }

    // Layer 3: Padded rounded screen frame + virtual camera + motion blur + 1px inset border
    let d_frame = sd_rounded_box(p_frame, frame_half, corner_radius);
    let frame_alpha = 1.0 - smoothstep(-0.5, 0.5, d_frame);

    if (frame_alpha > 0.0005) {
        let q = (frag_px - frame_origin) / frame_size;
        var screen_rgb = sample_screen_content(q);

        // Crisp 1px hairline inset border with subtle top bevel highlight
        let border_opacity = clamp(u.border_and_bg.x, 0.0, 1.0);
        if (border_opacity > 0.001) {
            let inner_ring = smoothstep(-1.6, -0.75, d_frame) * (1.0 - smoothstep(-0.25, 0.35, d_frame));
            let top_sheen = mix(0.78, 1.15, clamp(1.0 - q.y, 0.0, 1.0));
            let b_alpha = clamp(inner_ring * border_opacity * top_sheen, 0.0, 1.0);
            screen_rgb = mix(screen_rgb, vec3<f32>(1.0, 1.0, 1.0), b_alpha);
        }

        color = mix(color, screen_rgb, frame_alpha);
    }

    // Layer 5 (under pointer): Click ripple ring
    color = composite_click_ripple(color, frag_px, frame_origin, frame_size, frame_alpha);

    // Layer 4: Crisp HiDPI vector cursor overlay
    color = composite_cursor(color, frag_px, frame_origin, frame_size, frame_alpha);

    // Layer 6: Minimal monochrome keystroke pill HUD overlay
    color = composite_keystroke_hud(color, frag_px);

    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
