# Frameline — Technical & UX Specification (`SPEC.md`)

**Version:** 0.1.0-draft  
**Repository Target:** `isaquegozzi/frameline`  
**License:** MIT / Apache-2.0 (100% Clean-Room Open Source)  
**Primary Platforms:** Linux (Wayland/PipeWire first-class), Windows (DXGI), macOS (ScreenCaptureKit)

---

## 1. Clean-Room Research Methodology

This specification was authored strictly under **Path B (Autonomous Clean-Room Research)** without inspecting proprietary binaries, shaders, or assets:

- **Architectural References (Open Source):**
  - `CapSoftware/Cap` (Rust workspace separation: capture, project schema, `wgpu` compositor, desktop shell; PipeWire/ScreenCaptureKit/WGC platform traits).
  - `siddharthvaddem/openscreen` & `getopenscreen/openscreen` (MIT-licensed demo-studio workflow: click-driven zoom blocks, non-destructive trim/speed timeline, cursor smoothing, aspect-ratio export presets).
  - `obs-studio` (Wayland `xdg-desktop-portal` ScreenCast + PipeWire stream negotiation and `SPA_META_Cursor` handling).
- **Published Signal-Processing & Graphics Literature:**
  - *1€ Filter*: Casiez, Roussel, Vogel (CHI 2012) for low-jitter, low-lag pointer smoothing.
  - *Critically Damped Second-Order Spring*: closed-form analytical ODE integration (step-size independent across 30/60/120/180 Hz).
  - *Analytical Soft Drop Shadow*: Gaussian-convolved rounded rectangle via `erf` approximation (single-pass O(1) GPU fragment shader).
  - *Shutter-Angle Directional Motion Blur*: velocity-vector multi-tap accumulation in clip/UV space driven by instantaneous virtual camera motion.
- **Path A Readiness:** If a local third-party bundle is explicitly supplied later for behavioral comparison, `rea` (`reverse-engineer-anything`) may only be used for summary-first UX specification notes with Evidence IDs—never copying code, shaders, or assets.

---

## 2. Core Principle: Non-Destructive Project Bundle (`.frameline/`)

Frameline never burns zoom, cursor styling, rounded corners, shadows, or backgrounds into the raw recording. Every recording is captured as synchronized, independent tracks inside a directory bundle:

```text
<recording-name>.frameline/
├── project.json              # Canonical non-destructive edit state (versioned schema)
├── media/
│   ├── screen.mkv            # Raw screen capture (high-bitrate / near-lossless, cursor hidden when possible)
│   ├── audio_system.opus     # Optional isolated system/desktop audio track
│   ├── audio_mic.opus        # Optional isolated microphone track
│   └── webcam.mkv            # Optional isolated webcam stream
├── telemetry/
│   └── events.jsonl          # 120 Hz+ cursor, click, scroll, keystroke & window-focus events
├── assets/                   # Custom user wallpaper / overlay assets (copied or referenced)
└── cache/
    └── thumbnails/           # Scrubbing filmstrip thumbnails (regenerable, gitignored)
```

### 2.1 Monotonic Clock Synchronization

All media tracks and telemetry events share a single **monotonic clock origin** (`t0_ns`):

- Capture initializes `clock_origin = std::time::Instant::now()` (Linux `CLOCK_MONOTONIC`).
- The first accepted video frame establishes `stream_origin_ns`. Every subsequent video PTS, audio PTS, and telemetry sample stores relative nanoseconds `t_ns = sample_instant.saturating_duration_since(origin).as_nanos() as u64`.
- Because `t_ns` is monotonic (immune to NTP wall-clock jumps), telemetry alignment error stays `< 2 ms` across multi-hour recordings.

### 2.2 Telemetry Event Schema (`telemetry/events.jsonl`)

One compact JSON object per line (upgradeable to binary `events.bin` with identical Rust structs via `serde`):

```json
{"t_ns":1250400000,"x":0.7482,"y":0.2514,"visible":true,"cursor_kind":"default","kind":{"type":"mouse_down","button":"left"}}
```

| Field | Type | Range / Semantics |
| :--- | :--- | :--- |
| `t_ns` | `u64` | Nanoseconds since recording start (`0` = first frame). |
| `x`, `y` | `f32` | Normalized coordinates in `[0.0, 1.0]` relative to captured stream pixels (`(0,0)` top-left, `(1,1)` bottom-right). |
| `visible` | `bool` | Whether pointer is inside the captured source bounds and active. |
| `cursor_kind` | `enum` | `default \| pointer \| text \| crosshair \| move \| resize_ns \| resize_ew \| hidden` |
| `kind` | `tagged enum` | `move`, `mouse_down { button }`, `mouse_up { button }`, `scroll { dx, dy }`, `key_press { combo, label }`, `window_focus { title, app_id }` |

#### Multi-Monitor, Fractional Scaling & Transform Normalization (Linux/Hyprland)

Given global logical pointer position $(g_x, g_y)$ and captured monitor descriptor `(mon_x, mon_y, phys_w, phys_h, scale, transform)`:

1. Compute logical dimensions before rotation: $(l_w, l_h) = (\text{phys}_w / \text{scale},\ \text{phys}_h / \text{scale})$.
2. If `transform % 2 == 1` (90° or 270° rotation, e.g. vertical monitor `HDMI-A-1` with `transform = 1`), swap logical bounds: $(L_w, L_h) = (l_h, l_w)$; otherwise $(L_w, L_h) = (l_w, l_h)$.
3. Local normalized coordinates:
   $$u = \frac{g_x - \text{mon}_x}{L_w}, \qquad v = \frac{g_y - \text{mon}_y}{L_h}$$
4. `visible = (0.0 <= u <= 1.0) && (0.0 <= v <= 1.0)`; store clamped $(u, v) \in [0, 1]^2$.

---

## 3. Non-Destructive Timeline & Project Schema (`project.json`)

```json
{
  "schema_version": 1,
  "id": "uuid-v4",
  "name": "Demo Recording",
  "created_at": "2026-12-07T12:00:00Z",
  "source": {
    "video_path": "media/screen.mkv",
    "width": 1920,
    "height": 1080,
    "fps_num": 60,
    "fps_den": 1,
    "duration_ns": 5000000000,
    "cursor_embedded": false,
    "audio_system_path": null,
    "audio_mic_path": null
  },
  "timeline": {
    "trim_start_ns": 0,
    "trim_end_ns": 5000000000,
    "cuts": [],
    "speed_segments": [],
    "zoom_blocks": []
  },
  "canvas": {
    "aspect_ratio": "16:9",
    "output_width": 1920,
    "output_height": 1080,
    "background": { "type": "gradient", "preset": "obsidian_mist" },
    "padding": 0.08,
    "corner_radius_px": 18.0,
    "shadow_opacity": 0.55,
    "shadow_blur_px": 42.0,
    "shadow_offset_y_px": 16.0,
    "inset_border_opacity": 0.12
  },
  "camera": {
    "default_preset": "smooth",
    "dead_zone_ratio": 0.32,
    "motion_blur": {
      "enabled": true,
      "shutter_angle": 0.5,
      "preview_samples": 8,
      "export_samples": 12,
      "velocity_threshold": 0.08
    }
  },
  "cursor": {
    "enabled": true,
    "scale": 1.35,
    "smoothing": "smooth",
    "hide_idle_ms": 2500,
    "click_ripple": true,
    "velocity_tilt": true,
    "style": "macos_crisp"
  },
  "audio": {
    "mic_gain_db": 0.0,
    "mic_muted": false,
    "system_gain_db": 0.0,
    "system_muted": false
  }
}
```

### 3.1 Timeline Time-Mapping Function

Output timeline time $t_{\text{out}}$ maps deterministically to source time $t_{\text{src}}$ via piecewise-linear composition over:
1. Active intervals = `[trim_start_ns, trim_end_ns] \ union(cuts)`.
2. Speed multipliers $r_i \in [0.25, 4.0]$ applied to overlapping intervals (`dt_out = dt_src / r_i`).
3. Undo/Redo stack holds immutable command snapshots (`Vec<ProjectState>`, bounded at 100 entries) so every edit (zoom move/resize, split, cut, speed change, inspector tweak) is instantaneously reversible via `Ctrl/Cmd+Z` and `Ctrl/Cmd+Shift+Z`.

---

## 4. Exact Physics & Signal-Processing Specification

### 4.1 Cursor Smoothing — One-Euro Filter (`crates/frameline-core/src/cursor_smooth.rs`)

Given raw normalized pointer position $p_i = (x_i, y_i)$ sampled at interval $T_e = \max(t_i - t_{i-1}, 10^{-5}\text{ s})$, applied independently per axis:

$$\tau(f_c) = \frac{1}{2\pi f_c}, \qquad \alpha(T_e, f_c) = \frac{1}{1 + \tau(f_c)/T_e}$$

1. Derivative estimate: $\dot{x}_i = (x_i - \hat{x}_{i-1}) / T_e$
2. Filtered derivative: $\hat{\dot{x}}_i = \alpha(T_e, f_{d}) \dot{x}_i + (1 - \alpha(T_e, f_d)) \hat{\dot{x}}_{i-1}$
3. Adaptive cutoff frequency: $f_c = f_{c,\min} + \beta \cdot |\hat{\dot{x}}_i|$
4. Filtered position: $\hat{x}_i = \alpha(T_e, f_c) x_i + (1 - \alpha(T_e, f_c)) \hat{x}_{i-1}$

#### Presets (tuned for normalized `[0, 1]` coordinates at 60–240 Hz)

| Preset | $f_{c,\min}$ (Hz) | $\beta$ | $f_d$ (Hz) | Feel |
| :--- | :---: | :---: | :---: | :--- |
| `Off` | bypass | — | — | Exact raw cursor |
| `Crisp` | `2.4` | `4.0` | `1.5` | Tight tracking, removes micro-tremor |
| `Smooth` *(default)* | `1.2` | `2.2` | `1.0` | Balanced Screen Studio-like glide |
| `Cinematic` | `0.7` | `1.2` | `1.0` | Ultra-silky slow sweeps, soft inertia |

#### Idle Auto-Hide & Click Ripple
- **Idle fade:** If pointer displacement stays `< 0.002` normalized units for `hide_idle_ms` (default `2500 ms`) with no click events, cursor alpha smoothly fades `1.0 -> 0.0` over `250 ms` (`smoothstep`), and snaps back `0.0 -> 1.0` over `120 ms` upon movement.
- **Click scale & ripple:** On `mouse_down`, cursor scale dips subtly to `0.86` for `90 ms` and rebounds; an expanding anti-aliased ring grows from radius `r_0 = 6 px` to `r_1 = 26 px` over `340 ms` with cubic ease-out opacity `0.55 -> 0.0`.

### 4.2 Virtual Camera — Analytical Critically Damped Spring (`crates/frameline-core/src/spring.rs`)

Each camera scalar channel (`zoom`, `center_x`, `center_y`) integrates the exact second-order linear spring-damper ODE:

$$m \ddot{x} + c \dot{x} + k (x - x_{\text{target}}) = 0$$

Let $\omega_0 = \sqrt{k / m}$ (natural angular frequency) and $\zeta = c / (2 \sqrt{k m})$ (damping ratio), with displacement $d_0 = x_0 - x_{\text{target}}$ and initial velocity $v_0$:

- **Critically damped ($|\zeta - 1| < 10^{-5}$):**
  $$e = e^{-\omega_0 \Delta t}, \quad x(\Delta t) = x_{\text{target}} + e \cdot \big(d_0 + (v_0 + \omega_0 d_0)\Delta t\big)$$
  $$v(\Delta t) = e \cdot \big(v_0 - \omega_0 (v_0 + \omega_0 d_0)\Delta t\big)$$
- **Underdamped ($\zeta < 1$):** $\omega_d = \omega_0 \sqrt{1 - \zeta^2}$, $A = d_0$, $B = (v_0 + \zeta \omega_0 d_0)/\omega_d$,
  $$x(\Delta t) = x_{\text{target}} + e^{-\zeta \omega_0 \Delta t}(A \cos(\omega_d \Delta t) + B \sin(\omega_d \Delta t))$$
- **Overdamped ($\zeta > 1$):** closed-form dual-exponential decay $c_1 e^{r_1 \Delta t} + c_2 e^{r_2 \Delta t}$.

**Why analytical integration:**
- Unconditionally stable for *any* `dt > 0` (zero numerical blow-up, zero `NaN`/`Inf`).
- **Frame-rate invariant:** advancing 1 step of `dt = 1/30` produces the exact same position/velocity (within floating-point epsilon) as 2 steps of `dt = 1/60` or 4 steps of `dt = 1/120` when `target` is constant.

#### Spring Presets

| Preset | `stiffness` ($k$) | `damping` ($c$) | `mass` ($m$) | $\zeta$ | 95% Settle Time |
| :--- | :---: | :---: | :---: | :---: | :---: |
| `Snappy` | `280.0` | `33.47` | `1.0` | `1.00` | ~285 ms |
| `Smooth` *(default)* | `170.0` | `26.08` | `1.0` | `1.00` | ~365 ms |
| `Cinematic` | `105.0` | `20.49` | `1.0` | `1.00` | ~465 ms |

### 4.3 Auto-Zoom Heuristic, Dead-Zone & Strict Viewport Clamping (`auto_zoom.rs`)

1. **Trigger Extraction:**
   - Primary triggers: `mouse_down` events (left/right click) and `key_press` bursts.
   - Wayland no-`evdev` fallback triggers: `window_focus` transitions (from Hyprland IPC `.socket2.sock`) and **cursor dwell triggers** (pointer decelerates below `0.04 norm/s` after a deliberate travel of `>= 0.12 norm` and holds `>= 350 ms`).
2. **Temporal Clustering (Anti-Seasickness):**
   - Triggers occurring within `cluster_gap_ms = 1400 ms` are merged into a single `ZoomBlock` rather than oscillating in and out.
   - Each block receives `pre_roll_ms = 250 ms` lead-in before the first trigger and `post_hold_ms = 900 ms` hold after the last trigger.
   - Adjacent blocks separated by `< 600 ms` merge seamlessly; minimum block duration is `1200 ms`.
3. **Dead-Zone Follow Box:**
   - While zoomed ($s > 1.0$), the camera tracks the smoothed cursor only when the cursor leaves an inner dead-zone box centered on the current target:
     $$|p_x - c_x| > \frac{\text{dead\_zone\_ratio}}{2} \cdot w_v \quad \text{or} \quad |p_y - c_y| > \frac{\text{dead\_zone\_ratio}}{2} \cdot h_v$$
   - When exceeded, target shifts smoothly by just enough to pull the cursor back inside the dead-zone boundary—eliminating micro-jitter camera shake.
4. **Strict Boundary Clamping Invariant (Zero Out-of-Bounds Pixels):**
   - Given source aspect ratio $A_{\text{src}} = W_{\text{src}} / H_{\text{src}}$, inner frame aspect ratio $A_{\text{frame}}$, and zoom scale $s \ge 1.0$:
     - Horizontal visible fraction $w_v = \min(1.0,\ (A_{\text{frame}} / A_{\text{src}}) / s)$ (or $1/s$ when matching aspect).
     - Vertical visible fraction $h_v = \min(1.0,\ (A_{\text{src}} / A_{\text{frame}}) / s)$ (or $1/s$ when matching aspect).
     - Both the **spring target** AND the **evaluated camera center** are strictly clamped:
       $$c_x \in \left[\frac{w_v}{2},\ 1 - \frac{w_v}{2}\right], \qquad c_y \in \left[\frac{h_v}{2},\ 1 - \frac{h_v}{2}\right]$$
   - Invariant tested across all aspect ratios (`16:9`, `1:1`, `4:3`, `9:16`) and extreme corner clicks `(0.0, 0.0)`, `(1.0, 1.0)`: every sampled UV remains strictly inside `[0.0, 1.0]^2`.

---

## 5. Single-Pipeline GPU Compositor (`crates/frameline-render`)

**WYSIWYG Guarantee:** Both the real-time 60fps Studio preview and the final MP4/WebM/GIF export execute the **exact same `wgpu` pipeline and WGSL shader** (`studio_composite.wgsl`).

### 5.1 Composition Layers (Back-to-Front in Single Fragment Pass)

1. **Studio Backdrop:**
   - 10 curated studio gradient presets (subtle, refined palettes inspired by macOS/Linear studio backdrops—never loud neon), solid color, or custom image texture with separable Gaussian blur.
   - Subtle 1/255 triangular dither to eliminate 8-bit gradient banding.
2. **Analytical Soft Drop Shadow:**
   - Evaluates the Evan Wallace `erf`-based analytical Gaussian blur of the padded screen rounded rectangle with `(shadow_offset_y, shadow_blur, shadow_opacity)`.
   - Zero multi-pass blur buffers; O(1) per fragment; smooth penumbra even at `shadow_blur = 64px`.
3. **Screen Content Quad (SDF Squircle / Rounded Rect + Virtual Camera + Motion Blur):**
   - Computes signed distance to the padded inner screen frame with `corner_radius_px` and 1px analytical anti-aliasing.
   - Evaluates virtual camera crop UV at time $t$:
     $$\text{uv}(t) = c(t) + (q - 0.5) \cdot \begin{pmatrix} w_v(t) \\ h_v(t) \end{pmatrix}$$
   - **Directional & Zoom Motion Blur:** Computes instantaneous per-pixel UV displacement vector $\Delta \text{uv} = (\text{uv}(t + \Delta t_{\text{shutter}}/2) - \text{uv}(t - \Delta t_{\text{shutter}}/2))$. When $\|\Delta \text{uv}\| > \epsilon$, accumulates $N$ symmetric taps (`N = 8` preview, `N = 12` export) along the motion vector with triangular shutter weighting. Zero blur when camera is stationary (100% razor-sharp text!).
   - **Inset 1px Hairline Border:** Renders a crisp inner highlight ring (`rgba(255, 255, 255, inset_border_opacity)`) along the rounded boundary to anchor dark recordings against dark studio backdrops.
4. **Vector HiDPI Cursor & Click Ripple:**
   - Cursor position maps through the current virtual camera transform into output screen pixels:
     $$q_{\text{cursor}} = 0.5 + \frac{p_{\text{smooth}}(t) - c(t)}{(w_v(t),\ h_v(t))}$$
   - Rendered analytically in **output pixel space** (SDF crisp arrow polygon with white 1.5px stroke + dark fill + subtle drop shadow), optionally tilted by horizontal velocity (`clamp(vx * k, -12°, +12°)`). Remains razor-sharp even at `3.0×` zoom!
   - Click ripple rendered as a smooth anti-aliased radial ring centered at click location.
5. **Optional Keystroke Pill HUD:**
   - Minimal monochrome bottom-center pill displaying active shortcut chords (`Ctrl + K`, `Cmd + Shift + P`) fading cleanly after `1.2s`.

---

## 6. Studio UX & Export Specification

### 6.1 Mode 1 — Floating Recording Pill (Pre-Recording)
- Compact, translucent dark surface (`#131519` at 92% opacity, 1px hairline border), anchored bottom-center outside captured region when possible.
- Controls: Source selector (**Display / Window / Region**), quick toggles (**Mic**, **System Audio**, **Webcam**), subtle sober crimson **Record** trigger with optional `3-2-1` countdown.
- During recording: collapses to minimal indicator (`● 00:14 · Stop · Pause · Cancel`) excluded from screen capture when supported.

### 6.2 Mode 2 — Post-Recording Studio Editor
- **Surfaces:** `#0B0C0E` canvas, `#131519` inspector/chrome, `#1C1F26` elevated controls, `rgba(255,255,255,0.08)` hairline borders.
- **Typography:** `Inter` UI + `JetBrains Mono` (`font-variant-numeric: tabular-nums`) for timecodes, zoom scales, and slider values.
- **Layout:**
  - **Center (~70%):** 60fps WYSIWYG GPU preview canvas + click-to-set focal point overlay when a Zoom pill is selected.
  - **Right Inspector (300–320px, 4 concise tabs):**
    1. `Background` (10 curated presets, solid/image, padding, radius, shadow, aspect ratio `16:9 | 1:1 | 4:3 | 9:16`)
    2. `Zoom` (scale `1.2x–3.0x`, spring preset `Snappy | Smooth | Cinematic`, motion blur toggle/shutter)
    3. `Cursor` (size, smoothing preset, idle hide, click ripple, style)
    4. `Audio` (separate Mic & System gain sliders + mute)
  - **Bottom Timeline (2 crisp tracks):**
    1. **Video & Speed Track:** waveform/filmstrip, non-destructive trim handles, split (`S`) & cut segments, speed pills (`1.5x` / `2x`).
    2. **Zoom Pills Track:** draggable, edge-resizable pills representing auto & manual zoom blocks; clicking selects & enables direct focal-point adjustment on preview.
- **1-Click Export Popover:**
  - Presets: `Web / X / LinkedIn (1080p60 H.264)`, `4K Crisp (2160p60 H.264/HEVC)`, `Compact GIF (720p 20fps 2-pass)`.
  - Live estimated file size, real progress bar, render FPS readout, clean cancel, and **Copy to Clipboard** action.
- **Keyboard Shortcuts:** `Space` (play/pause), `Z` (add zoom at playhead), `S` (split), `Delete`/`Backspace` (delete selected block/segment), `Ctrl/Cmd+Z` / `Ctrl/Cmd+Shift+Z` (undo/redo), `Ctrl/Cmd+E` (export).

---

## 7. Performance & Quality Targets (v0.1 Acceptance Gates)

| Metric | Target | Verification Method |
| :--- | :--- | :--- |
| Idle Studio RAM | `< 150 MB` RSS (vs >350 MB Electron) | `benchmarks/run.sh` |
| Cold Start to Ready | `< 450 ms` | `benchmarks/run.sh` |
| Preview Compositor Frame Time | `< 4 ms` / frame (1080p on RTX 3060 Vulkan) | GPU timing in `frameline-render` |
| 1080p60 Export Speed (NVENC) | `> 120 fps` (>2× realtime) | `frameline render` + `ffprobe` |
| Memory Stability | Zero monotonic RSS leak over 600+ frames | Headless stress test |
| Clippy & Production Safety | Zero warnings, zero `unwrap()`/`expect()` in core/render/capture | `cargo clippy -- -D warnings` |
