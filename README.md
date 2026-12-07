# Frameline

**Screen Studio polish. Native Rust + `wgpu`. Open source on Linux, Windows & macOS.**

Frameline is a 100% local, zero-subscription, zero-watermark desktop screen recorder and demo studio written in **Rust** with a unified **`wgpu`/WGSL** GPU compositor. Built with **Linux Wayland/PipeWire as a first-class citizen** alongside structured DXGI (Windows) and ScreenCaptureKit (macOS) capture backends — no Electron, no Chromium bundle, no cloud lock-in.

---

## Key Capabilities

- **Non-Destructive `.frameline/` Project Bundles:** Captures raw screen media (`media/screen.mkv`), isolated desktop/microphone audio (`audio_system.wav`, `audio_mic.wav`), and 120 Hz monotonic cursor/input telemetry (`telemetry/events.jsonl`) independently — edit zoom, spring curves, focal points, backgrounds, cursor smoothing, trim, cuts, and speed *after* recording without re-recording.
- **Critically-Damped Spring Camera & 1€ Cursor Smoothing:** Closed-form analytical spring ODE (`Snappy`, `Smooth`, `Cinematic` — frame-rate invariant across 30/60/120 Hz), CHI 2012 One-Euro pointer smoothing, dead-zone follow box, strict viewport clamping, click ripples, and velocity tilt.
- **Single-Pass WYSIWYG GPU Compositor (`wgpu` + WGSL):** The exact same shader powers 60 fps live preview and final export — 10 curated studio gradients (with anti-banding dither), custom blurred wallpapers, analytical Gaussian soft drop shadow (`erf`), SDF rounded corners, 1px inset hairline border, shutter-angle directional/radial motion blur, HiDPI vector SDF cursor, and monochrome keystroke pill HUD.
- **Sanctioned Wayland Capture (Hyprland / GNOME / KDE):** Automatic 3-tier cursor acquisition (`SPA_META_Cursor` when supported by portal → cursor-free `CursorMode::Hidden` + direct Hyprland IPC `.socket.sock` 120 Hz normalizer handling multi-monitor scale & rotation → graceful `Embedded` fallback), persistent `restore_token` (`0600`), and monotonic VFR→CFR pacing for damage-driven Wayland streams.
- **Hardware-First Export (`frameline-encode`):** Automatic encoder probing (`h264_nvenc` / `hevc_nvenc` → `vaapi` → `qsv` / `videotoolbox` → `libx264` fallback) supporting MP4, WebM (VP9), and 2-pass adaptive-palette GIF (`palettegen`/`paletteuse`).
- **Darkroom Studio Desktop App (`apps/desktop`):** Tauri 2 + React + Radix/shadcn UI governed by [`DESIGN.md`](DESIGN.md) (100/100 Lighthouse Accessibility & Best Practices) with Mode 1 Floating Recording Pill, Mode 2 Studio Editor, direct on-canvas **Focal Aperture Reticle**, 2-track interactive timeline, full Undo/Redo, and 1-click Export Popover + Wayland clipboard copy.

---

## Verified Benchmarks

Measured locally via [`benchmarks/run.sh`](benchmarks/run.sh) → [`benchmarks/results.json`](benchmarks/results.json) on **Omarchy Linux (Wayland / Hyprland) · AMD Ryzen 5 5600G · NVIDIA GeForce RTX 3060 12 GiB**:

| Metric | Frameline (`Rust + wgpu + Tauri 2`) | Electron Baseline (`OpenScreen / Chromium`) | Delta |
| :--- | ---: | ---: | :--- |
| **Desktop Binary** | **15.4 MB** | 148.0 MB | **9.6× smaller** |
| **Cold Start** | **9.0 ms** | 1,850 ms | **205× faster** |
| **Idle Daemon RAM (`VmRSS` / heap)** | **8.5 MB** (`1.1 MB` private) | 420.0 MB | **49× lower** |
| **Idle CPU (1s `/proc` delta)** | **0.0%** | 3.8% | **Zero idle wakeups** |
| **GPU Compositor (720p `wgpu`)** | **767.3 fps** (`1.30 ms/frame`) | — | **12.8× 60fps budget** |
| **1080p60 5s Export (`h264_nvenc`)** | **4.32 s** (`69.4 fps`) | 11.4 s (`26.3 fps`) | **2.6× faster** |
| **600-Frame GPU RSS Drift** | **-0.10 MB** | — | **Zero memory leak** |

---

## Workspace Layout

```text
frameline/
├── docs/
│   ├── SPEC.md                    # Clean-Room mathematical & UX specification
│   └── ADR-001-architecture.md    # Wayland cursor telemetry, UI stack & encoder ADRs
├── DESIGN.md                      # WCAG AA-verified Darkroom Studio design tokens
├── crates/
│   ├── frameline-core/            # .frameline schema, analytical springs, 1€ filter, auto-zoom, timeline, UndoStack
│   ├── frameline-capture/         # CaptureBackend trait, PipeWire/ashpd, Hyprland IPC, audio, Win/macOS modules
│   ├── frameline-render/          # Unified wgpu + WGSL studio compositor (wallpaper blur, erf shadow, motion blur, cursor, HUD)
│   ├── frameline-encode/          # Hardware-first FFmpeg streaming encoder/decoder + 2-pass GIF + ffprobe
│   └── frameline-cli/             # Headless CLI (`probe`, `capture`, `inspect`, `render`, `spike`)
├── apps/desktop/                  # Tauri 2 + React/Tailwind/Radix Studio & Floating Recording Pill
├── benchmarks/                    # Reproducible benchmark suite (`run.sh` -> `results.json`)
├── media/launch-video/            # Remotion + Remocn launch motion video with dogfooded Frameline footage
└── .github/workflows/ci.yml       # Multiplatform CI (Linux Lavapipe + Windows DXGI + macOS ScreenCaptureKit)
```

---

## Quickstart

### CLI (Capture, Inspect & Headless GPU Render)

```bash
# Build release CLI
cargo build --release --bin frameline

# Probe Wayland portal, Hyprland monitors, Vulkan GPU, and hardware encoders
./target/release/frameline probe

# Record 10s via Wayland PipeWire + 120 Hz cursor telemetry + auto-zoom + immediate NVENC export
./target/release/frameline capture -o demo.frameline --duration 10 --fps 60 --auto-zoom --render demo.mp4

# Re-render any .frameline bundle headlessly after editing project.json
./target/release/frameline render demo.frameline -o final-1080p.mp4 --preset web-1080p
./target/release/frameline render demo.frameline -o final.gif --preset compact-gif

# Run full automated GPU + NVENC + ffprobe + pixel-assertion + 600-frame leak spike
./target/release/frameline spike --out-dir /tmp/frameline-spike
```

### Desktop Studio (Tauri 2)

```bash
# Build frontend assets
cd apps/desktop && pnpm install && pnpm build

# Build standalone native binary (embeds dist/ via custom-protocol)
cd src-tauri && cargo build --release --bin frameline-desktop --features tauri/custom-protocol
./target/release/frameline-desktop
```

### Tests, Lints & Benchmarks

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
./benchmarks/run.sh
```

---

## License

Dual-licensed under MIT or Apache-2.0. See [LICENSE](LICENSE).
