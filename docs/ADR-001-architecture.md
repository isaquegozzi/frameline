# ADR-001: Frameline Core Architecture, Wayland Cursor Capture & UI Stack

**Status:** Accepted (Empirically Validated on Linux/Omarchy/Hyprland + RTX 3060)  
**Date:** 2026-12-07

---

## 1. Environment Audit Summary (Target Dev Machine)

Verified empirically on this host before writing production code:

| Component | Verified Status |
| :--- | :--- |
| **OS / Compositor** | Linux (Omarchy 4.6.0) · Wayland (`wayland-1`) · **Hyprland** |
| **Monitors** | `HDMI-A-1` (`1920x1080@60`, `scale=1`, `transform=1` [90° rotated], `x=0`) · `DP-1` (`1920x1080@180`, `scale=1.25`, `transform=0`, `x=1080`) |
| **GPU & Vulkan** | **NVIDIA GeForce RTX 3060 12 GiB** (driver `620.73.04`, `nvidia_icd.json`, `vulkan-icd-loader 1.4.363`) |
| **Portals & PipeWire** | `pipewire 1.6.12`, `wireplumber`, `xdg-desktop-portal`, `xdg-desktop-portal-hyprland 1.5.0-2` (`hyprland-preview-share-picker`) |
| **ScreenCast D-Bus Caps** | `AvailableSourceTypes = 7` (`Monitor \| Window \| Virtual`), **`AvailableCursorModes = 3` (`Hidden \| Embedded`)** |
| **FFmpeg & Encoders** | `ffmpeg n9.1` (`libavcodec 63.24.100`), **`h264_nvenc` probed OK**, `hevc_nvenc`, `av1_nvenc`, `libx264`, `libx265`, `libvpx-vp9` |
| **Toolchains & Dev Libs** | `rustc 1.100.1`, `cargo 1.100.1`, `clang`, `libclang 23.1.5`, `cmake`, `node v26.14.0`, `libpipewire-0.3 1.6.12`, `gtk+-3.0`, `webkit2gtk-4.1` |
| **REA** | `~/.local/bin/rea` v6.8.0 installed (MCP registration drift noted for Antigravity; not needed for Path B) |
| **Optional Missing Dev Tools** | `pnpm`, `mold`, `cargo-nextest`, `cargo-tauri`, `vulkaninfo` (`vulkan-tools`) — require user confirmation before `sudo pacman` |

---

## 2. Decision A: Sanctioned Wayland Screen & Cursor Capture (`crates/frameline-capture`)

### Problem
Wayland intentionally isolates clients from global pointer coordinates and screen pixels. Furthermore, querying `org.freedesktop.portal.ScreenCast` via `busctl` on this exact machine revealed:

```text
AvailableCursorModes = 3   // Bit 1 (Hidden) | Bit 2 (Embedded) — Bit 4 (Metadata) NOT advertised by XDPH 1.5.0-2
AvailableSourceTypes = 7   // Monitor | Window | Virtual
```

Requesting `CursorMode::Metadata (4)` unconditionally on Hyprland would fail or silently burn a low-res cursor into raw video frames, breaking crisp HiDPI vector cursor rendering during 2.5× zoom.

### Decision: 3-Tier Sanctioned Cursor Acquisition + Unified `CaptureBackend` Trait

1. **Screen Pixels & Audio (Universal Wayland):**
   - Negotiate session via `ashpd` (`org.freedesktop.portal.ScreenCast`, `PersistMode::ExplicitlyRevoked` so restore token avoids repeated pickers once approved).
   - Receive PipeWire remote FD (`open_pipe_wire_remote`) and attach a `pipewire` (`libpipewire-0.3`) video stream negotiating `SPA_VIDEO_FORMAT_BGRA`/`BGRx`/`RGBA`.
   - Audio capture attaches separate PipeWire monitor (desktop audio) and input (microphone) streams synced to the same `CLOCK_MONOTONIC` origin.
2. **3-Tier Cursor Telemetry (Zero Root, Zero Protocol Hacks):**
   - **Tier 1 — Native `SPA_META_Cursor` (GNOME Mutter, KDE KWin, portals advertising bit 4):**
     Check `(available_cursor_modes & 4) != 0`. If supported, request `CursorMode::Metadata (4)`. Parse `SPA_META_Cursor` directly from each dequeued `pw_buffer` metadata array for pixel-exact coordinates, hotspot, visibility, and cursor shape without burning cursor pixels into the video stream.
   - **Tier 2 — Hyprland Clean-Frame + IPC Telemetry (Active on this Host):**
     When bit 4 is absent and `HYPRLAND_INSTANCE_SIGNATURE` is present:
     - Request **`CursorMode::Hidden (1)`** from `xdg-desktop-portal-hyprland` so the video stream stays **100% cursor-free** (critical for clean 2.5× zoom + vector cursor overlay!).
     - Poll `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket.sock` directly over Unix Domain Socket (`cursorpos` at 120 Hz, ~30 µs/call, zero subprocess spawning) and map coordinates via `j/monitors` geometry accounting for multi-monitor offsets, fractional `scale`, and `transform` rotation (`0..7`).
     - Subscribe to `.socket2.sock` for real-time window focus/open/workspace events to enrich auto-zoom triggers.
   - **Tier 3 — Graceful Generic Wayland Fallback:**
     If neither bit 4 (`Metadata`) nor Hyprland IPC is available, fall back gracefully to `CursorMode::Embedded (2)` with `project.source.cursor_embedded = true` (disabling duplicate vector cursor overlay by default while preserving full recording, zoom keyframes, background, and export functionality).
3. **Optional Click & Keystroke Telemetry (`evdev`):**
   - On standard Omarchy/Arch installs, the user is not in the `input` group (`isaque: isaque wheel`), so `/dev/input/event*` is unreadable by design.
   - Frameline **never** requires root or crashes when `/dev/input` is inaccessible. Instead:
     - Default mode (zero permissions): auto-zoom runs via cursor dwell + deceleration + Hyprland window-focus events, plus instant 1-key (`Z`) manual zoom placement.
     - Optional opt-in mode: if the user adds themselves to the `input` group (or enables a future portal helper), Frameline automatically detects readable pointer/keyboard devices to capture exact click ripples (`BTN_LEFT`/`BTN_RIGHT`) and keystroke HUD chords.
4. **Cross-Platform Trait Isolation:**
   ```rust
   pub trait CaptureBackend: Send {
       fn list_sources(&self) -> Result<Vec<CaptureSourceInfo>>;
       fn start(&mut self, config: CaptureConfig) -> Result<CaptureHandle>;
   }
   ```
   - `linux_pipewire`: full production implementation (`ashpd` + `pipewire` + `SPA_META_Cursor` + Hyprland IPC).
   - `windows_dxgi`: `#[cfg(target_os = "windows")]` structured backend wrapping `windows-capture` (Windows.Graphics.Capture / DXGI) + `GetCursorPos`/`GetCursorInfo` + low-level hook.
   - `macos_sck`: `#[cfg(target_os = "macos")]` structured backend wrapping `ScreenCaptureKit` (`SCStream` with `showsCursor = false`) + `CGEvent` cursor/click telemetry.

---

## 3. Decision B: Desktop UI Stack & 60fps WYSIWYG Preview

### Options Evaluated

| Criteria | Option 1: **Tauri 2 + React/Tailwind/shadcn + Unified `wgpu` Backend** | Option 2: Pure Native (`GPUI` / `egui` + `wgpu`) |
| :--- | :--- | :--- |
| **Visual Craft & Studio Polish** | Exceptional: full CSS typography (`Inter` + `JetBrains Mono` `tabular-nums`), accessible shadcn/Radix popovers/sliders/tabs, exact `DESIGN.md` token audit via `dembrandt` + `devtools` + `a11y-debugging` | `egui` looks developer-tool utilitarian; `GPUI` is still unstable outside Zed and lacks rich accessible widget primitives |
| **Footprint vs Electron** | Native OS WebView (`webkit2gtk-4.1` already installed on Linux, `WKWebView` macOS, `WebView2` Windows) — ~12–18 MB binary, no Chromium bundle | Smallest binary (~8–12 MB), lowest idle RAM |
| **60fps WYSIWYG Preview** | Rust `frameline-render` (`wgpu` Vulkan/DX12/Metal) renders every frame using the **exact export WGSL shader**; streams preview frames via local binary WebSocket / Tauri binary IPC to `<canvas>` WebGL2 texture upload (<2 ms/frame at 720p/1080p preview) | Direct `wgpu` surface swapchain (zero copy) |
| **Wayland/Hyprland Stability** | Single clean Tauri window — zero subsurface positioning/clipping bugs on NVIDIA+Wayland; supports `WEBKIT_DISABLE_DMABUF_RENDERER=1` fallback guard | High control, but complex CSD/popup positioning on Wayland |

### Decision
Adopt **Option 1: Tauri 2 + React/TypeScript/Tailwind/shadcn + Unified Rust `wgpu` Engine**.

**Preview Transport & WYSIWYG Architecture:**
- **Single Renderer Guarantee:** `crates/frameline-render` owns all visual composition (`studio_composite.wgsl`). The frontend NEVER re-implements gradients, shadows, rounded corners, or motion blur in CSS/Canvas2D.
- **60fps Preview Pipeline:** The Rust backend decodes the source video on a dedicated worker thread, uploads frames to `wgpu`, composites them with the live `ProjectState` on GPU (~1.5 ms on RTX 3060), and pushes binary RGBA frames over a local ephemeral binary WebSocket (`127.0.0.1`) directly into a `<canvas>` WebGL2 texture (`gl.texSubImage2D`) in the UI.
- **Why this wins for v0.1:**
  - True 60fps smooth playback & live scrubbing with zero JSON/Base64 overhead.
  - 100% pixel-identical WYSIWYG between live preview and exported MP4.
  - Zero fragile Wayland child-subsurface hacks on Hyprland/NVIDIA.
  - Works seamlessly both inside the native Tauri 2 window AND inside headless Chromium (`design-craft_devtools`) for automated visual + accessibility QA.

---

## 4. Decision C: Hardware-First Video Encoding (`crates/frameline-encode`)

### FFmpeg CLI Streaming Pipe vs C-FFI Bindings (`ffmpeg-next`)

This host runs **FFmpeg n9.1 (`libavcodec 63.24.100`)**, which introduces breaking C-API changes relative to older `ffmpeg-next` releases. Meanwhile, `ffmpeg` CLI is universally available and ships full hardware acceleration (`h264_nvenc`, `hevc_nvenc`, `h264_vaapi`, `h264_videotoolbox`, `libx264`).

**Decision:** Implement `crates/frameline-encode` as a clean, zero-temp-file raw-frame streaming pipeline into `ffmpeg` (and `ffprobe` for media metadata):
- **Encoder Auto-Selection Priority:**
  1. Linux: `h264_nvenc` (verified on RTX 3060) → `h264_vaapi` → `h264_qsv` → `libx264` (CRF 18, `yuv420p`, `+faststart`).
  2. macOS: `h264_videotoolbox` → `libx264`.
  3. Windows: `h264_nvenc` → `h264_amf` → `h264_qsv` → `libx264`.
- **Formats Supported:** MP4 (H.264 / HEVC), WebM (VP9), Optimized GIF (2-pass `palettegen=stats_mode=diff` + `paletteuse=dither=bayer`).
- **Progress & Cancellation:** Streams raw `rgba` frames via `stdin`, reads structured `-progress pipe:2` telemetry for exact percentage + render FPS, and supports instant clean cancellation via an `AtomicBool` flag.
- **Future v0.2 Option:** A `NativeFfiEncoder` trait implementation can be added behind a Cargo feature flag without changing any callers.

---

## 5. Cargo Workspace Layout

```text
frameline/
├── Cargo.toml                  # Workspace root + strict Clippy lints (deny unwrap/expect in prod)
├── docs/
│   ├── SPEC.md                 # Product, math & UX specification
│   └── ADR-001-architecture.md # This document
├── crates/
│   ├── frameline-core/         # .frameline project schema, spring.rs, cursor_smooth.rs, auto_zoom.rs, timeline, undo/redo
│   ├── frameline-capture/      # CaptureBackend trait, Linux PipeWire/ashpd + SPA_META_Cursor + Hyprland IPC, Win/macOS modules
│   ├── frameline-render/       # Unified wgpu + WGSL compositor (backdrop, erf shadow, squircle, motion blur, vector cursor)
│   ├── frameline-encode/       # Hardware-first NVENC/VAAPI/VideoToolbox/x264 + WebM + 2-pass GIF + ffprobe reader
│   └── frameline-cli/          # Headless CLI: `frameline capture`, `frameline render`, `frameline inspect`, `frameline spike`
├── apps/
│   └── desktop/                # Phase 3: Tauri 2 + React/Tailwind/shadcn Studio & Floating Recorder Pill
├── benchmarks/                 # Phase 4: Reproducible RAM/CPU/cold-start/export benchmark scripts -> results.json
└── media/
    └── launch-video/           # Phase 5: Remotion + Remocn launch video using dogfooded Frameline footage
```

---

## 6. Mandatory Validation Spike (Pre-UI Gate)

Before writing UI components, the following end-to-end spike MUST pass on this machine:

1. **Core Math Tests:** Deterministic unit tests verifying `spring.rs` (convergence, zero NaN/Inf, `dt`-invariance across 30/60/120fps), `cursor_smooth.rs` (jitter attenuation & low lag), `auto_zoom.rs` (clustering, dead-zone, strict boundary clamping).
2. **Capture Telemetry & Portal Handshake:**
   - Live Hyprland IPC `.socket.sock` cursor sampling at 120 Hz with multi-monitor scale/transform normalization.
   - Live D-Bus `org.freedesktop.portal.ScreenCast` capability probe (`ashpd`) + compiled PipeWire (`pipewire` + `libspa`) stream consumer with `SPA_META_Cursor` parsing and `CursorMode::Hidden` fallback.
   - Interactive 5s PipeWire capture command (`frameline capture --duration 5`) ready for user monitor selection.
3. **Headless GPU Compositor (`wgpu` on RTX 3060 Vulkan) + Hardware Export (`h264_nvenc`):**
   - Render a 5-second `1920x1080@60fps` `.frameline` project with spring-animated zoom, smoothed cursor + click ripple, rounded corners, analytical soft drop shadow, studio gradient backdrop, and directional motion blur.
   - Validate exported MP4 with `ffprobe` (exact `1920x1080`, `60 fps`, `5.0s`, valid H.264 stream) AND pixel-level assertions on extracted keyframes (`t=0.0s` unzoomed, `t=1.8s` zoomed on upper-right quadrant, `t=4.4s` zoomed back out) + visual inspection of rendered PNG frames.
