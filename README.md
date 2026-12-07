<div align="center">

<img src="apps/desktop/src-tauri/icons/128x128.png" alt="Frameline logo" width="84" height="84" />

# Frameline

**Screen Studio polish. Native Rust + `wgpu`. 100% local & open source on Linux, Windows & macOS.**

[![CI](https://github.com/isaquegozzi/frameline/actions/workflows/ci.yml/badge.svg)](https://github.com/isaquegozzi/frameline/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/isaquegozzi/frameline?color=E8A44C&label=release)](https://github.com/isaquegozzi/frameline/releases/latest)
[![License](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-A6A39B)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.85%2B-F4F2EC?logo=rust&logoColor=090A0C)](Cargo.toml)
[![Platforms](https://img.shields.io/badge/platforms-Linux%20Wayland%20%7C%20Windows%20%7C%20macOS-17191E)](#installation)

[Why Frameline](#why-frameline) · [Screenshots](#-screenshots) · [Benchmarks](#-verified-benchmarks) · [Installation](#-installation) · [CLI](#-cli-quickstart) · [Architecture](#-architecture)

<br />

<img src="docs/images/frameline-preview.webp" alt="Frameline — Native Rust + wgpu screen recorder and demo studio preview" width="880" />

<sub>
  <strong>Full 1080p60 Launch Videos (dogfooded with Frameline):</strong>
  <a href="https://github.com/isaquegozzi/frameline/releases/latest">16:9 Master (MP4)</a> ·
  <a href="https://github.com/isaquegozzi/frameline/releases/latest">9:16 Vertical (MP4)</a>
</sub>

</div>

---

## Why Frameline?

Most screen-studio recorders are either **macOS-only paid subscriptions** (Screen Studio) or **heavy Electron/Chromium bundles** (~150 MB binary, ~400 MB idle RAM). **Frameline** is built from scratch in **Rust** with a single **`wgpu`/WGSL** GPU compositor shared between real-time 60 fps preview and hardware-accelerated export — with **Linux Wayland / PipeWire as a first-class citizen**.

- **Non-Destructive `.frameline/` Bundles:** Records raw screen video (`media/screen.mkv`), isolated system & mic audio (`audio_system.wav`, `audio_mic.wav`), and 120 Hz monotonic pointer/input telemetry (`telemetry/events.jsonl`) independently. Edit zoom blocks, spring curves, focal points, backgrounds, padding, cursor smoothing, cuts, trim, and speed **after recording** — never re-record a demo for a framing tweak.
- **Critically-Damped Spring Camera & 1€ Cursor Filter:** Closed-form frame-rate-invariant analytical spring ODE (`Snappy`, `Smooth`, `Cinematic`), CHI 2012 One-Euro cursor smoothing (zero jitter at low speed, zero lag on fast sweeps), dead-zone viewport follow, strict edge clamping, click ripples, and velocity tilt.
- **Single-Pass WYSIWYG GPU Compositor (`wgpu` + WGSL):** The exact same shader powers the live WebGL2 preview and final export — 10 studio gradients with anti-banding dither, custom blurred wallpapers, analytical `erf` Gaussian soft shadow, SDF rounded corners + 1px inset hairline, shutter-angle directional/radial motion blur, HiDPI SDF cursor, and monochrome keystroke HUD.
- **Sanctioned Linux Wayland / PipeWire Capture:** Works cleanly on Hyprland, Sway, GNOME, and KDE without root or X11 hacks — 3-tier cursor capture (`SPA_META_Cursor` → `CursorMode::Hidden` + Hyprland IPC `.socket.sock` 120 Hz normalizer with multi-monitor rotation/scale support → `Embedded` fallback), per-monitor portal `restore_token` storage (`0600`), Window & `slurp` Area capture, and monotonic VFR→CFR frame pacing.
- **Hardware-First Export (`frameline-encode`):** Automatic hardware encoder selection (`h264_nvenc` / `hevc_nvenc` → `vaapi` → `qsv` / `videotoolbox` → `libx264` fallback) supporting MP4, WebM (VP9), and 2-pass adaptive-palette GIF.

---

## 📸 Screenshots

### Studio Editor — Anodized Obsidian Darkroom & Real Video Filmstrip
<img src="docs/images/studio-editor.png" alt="Frameline Studio Editor showing GPU-composited preview, background inspector, and 2-track filmstrip timeline" width="100%" />

<table>
  <tr>
    <td width="50%">
      <strong>Optical Focal Aperture & Spring Zoom Inspector</strong><br />
      <sub>Drag the Cinema Tungsten reticle directly on canvas to lock zoom focus, pick spring physics (<code>Snappy</code> / <code>Smooth</code> / <code>Cinematic</code>), and tune shutter-angle motion blur.</sub><br /><br />
      <img src="docs/images/focal-aperture.png" alt="Focal Aperture Reticle and Zoom Spring Inspector" width="100%" />
    </td>
    <td width="50%">
      <strong>Hardware-First Export Popover</strong><br />
      <sub>One-click <code>Web 1080p60</code>, <code>4K Crisp HEVC</code>, or <code>Compact 2-Pass GIF</code> with automatic NVENC/VAAPI/VideoToolbox detection and Wayland clipboard copy.</sub><br /><br />
      <img src="docs/images/export-popover.png" alt="Hardware-first Export Studio Master popover" width="100%" />
    </td>
  </tr>
</table>

### Recorder Viewfinder & Machined Capture Deck
<img src="docs/images/recorder-deck.png" alt="Frameline Recorder Viewfinder with Display/Window/Area source selector, monitor picker, audio controls, and crimson shutter button" width="100%" />

---

## ⚡ Verified Benchmarks

Measured reproducibly via [`benchmarks/run.sh`](benchmarks/run.sh) → [`benchmarks/results.json`](benchmarks/results.json) on **Omarchy Linux (Wayland / Hyprland) · AMD Ryzen 5 5600G · NVIDIA GeForce RTX 3060 12 GiB**:

| Metric | Frameline (`Rust + wgpu + Tauri 2`) | Electron Baseline (`Chromium`) | Delta |
| :--- | ---: | ---: | :--- |
| **Desktop Binary Size** | **15.4 MB** (`17 MB` standalone) | 148.0 MB | **9.6× smaller** |
| **Cold Start** | **9.0 ms** | 1,850 ms | **205× faster** |
| **Idle Daemon RAM (`VmRSS` / heap)** | **8.5 MB** (`1.1 MB` private) | 420.0 MB | **49× lower** |
| **Idle CPU (`1s /proc` delta)** | **0.0%** | 3.8% | **Zero idle wakeups** |
| **Live Studio Preview E2E (GPU → WebGL2)** | **59.8 fps** (`1.56 ms` GPU render) | — | **Locked 60 fps, 0 React re-renders** |
| **GPU Compositor Throughput (720p `wgpu`)** | **767.3 fps** (`1.30 ms/frame`) | — | **12.8× 60 fps budget** |
| **1080p60 5s Export (`h264_nvenc`)** | **4.32 s** (`69.4 fps`) | 11.4 s (`26.3 fps`) | **2.6× faster** |
| **600-Frame GPU RSS Drift** | **-0.10 MB** | — | **Zero memory leak** |

---

## 📦 Installation

### Option 1: Prebuilt Releases (Recommended)
Download the latest release from [**GitHub Releases**](https://github.com/isaquegozzi/frameline/releases/latest):

| Platform | Package | Notes |
| :--- | :--- | :--- |
| **Linux (x86_64)** | `.tar.gz` · `.deb` · `.AppImage` | Wayland/PipeWire (`xdg-desktop-portal`, `ffmpeg`, `wl-copy` optional) |
| **Windows (x86_64)** | `.msi` | Built automatically via GitHub Actions |
| **macOS (Apple Silicon)** | `.dmg` | Built automatically via GitHub Actions |

#### Quick Linux Portable Tarball Install
```bash
tar -xzf frameline-v0.1.0-linux-x86_64.tar.gz
cd frameline-linux-x86_64
./install.sh
```

### Option 2: Build & Install Locally on Linux (Arch / Omarchy / Ubuntu / Fedora)

**Runtime & build dependencies (Arch / Omarchy):**
```bash
sudo pacman -S rustup ffmpeg pipewire xdg-desktop-portal grim slurp wl-clipboard webkit2gtk-4.1 gtk3 pnpm clang cmake pkgconf
```

**Clone, build standalone desktop app + CLI, and install into your app launcher:**
```bash
git clone https://github.com/isaquegozzi/frameline.git
cd frameline

# Build Studio frontend + standalone Tauri 2 binary + CLI
cd apps/desktop && pnpm install && pnpm build
cd src-tauri && cargo build --release --bin frameline-desktop --features tauri/custom-protocol
cd ../../.. && cargo build --release --bin frameline

# Install desktop launcher (~/.local/share/applications/frameline.desktop), icon & binaries
./scripts/install-local.sh
```

> **Note (Legacy NVIDIA Wayland drivers `< 555`):** Frameline uses hardware GPU DMABUF compositing by default for 60 fps playback. If an older NVIDIA driver ever presents a blank WebKitGTK window, launch with `FRAMELINE_DISABLE_DMABUF=1 frameline-desktop`.

---

## ⌨️ Studio Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Space` | Play / Pause preview |
| `Z` | Insert zoom block at playhead (or double-click Zoom lane) |
| `S` | Insert non-destructive cut segment at playhead |
| `Delete` / `Backspace` | Remove selected zoom, speed, or cut segment |
| `Ctrl/Cmd + Z` / `Ctrl/Cmd + Shift + Z` | Undo / Redo (100-step history) |
| `Ctrl/Cmd + E` | Open / close Export Studio Master popover |
| `Esc` | Dismiss popover or clear selection |

---

## 🖥️ CLI Quickstart

Frameline also ships a standalone headless CLI (`frameline`) for scripted recordings, CI checks, and batch re-renders:

```bash
# Probe Wayland portal, Hyprland monitors, Vulkan GPU, and hardware encoders
frameline probe

# Record 10s via Wayland PipeWire + 120 Hz cursor telemetry + auto-zoom + immediate NVENC export
frameline capture -o demo.frameline --duration 10 --fps 60 --auto-zoom --render demo.mp4

# Re-render any .frameline bundle headlessly after editing project.json
frameline render demo.frameline -o final-1080p.mp4 --preset web-1080p
frameline render demo.frameline -o final-4k.mp4 --preset crisp-4k
frameline render demo.frameline -o final.gif --preset compact-gif

# Inspect bundle metadata, zoom blocks, and telemetry statistics
frameline inspect demo.frameline

# Run automated GPU + encoder + ffprobe + pixel-assertion + 600-frame RSS leak spike
frameline spike --out-dir /tmp/frameline-spike
```

---

## 🧱 Architecture

```text
frameline/
├── docs/
│   ├── SPEC.md                    # Clean-room mathematical & UX specification
│   ├── ADR-001-architecture.md    # Wayland cursor telemetry, UI stack & encoder ADRs
│   └── images/                    # README retina screenshots & animated WebP demo
├── DESIGN.md                      # Anodized Obsidian & Cinema Tungsten design tokens (WCAG AA)
├── crates/
│   ├── frameline-core/            # .frameline schema, analytical springs, 1€ filter, auto-zoom, timeline, UndoStack
│   ├── frameline-capture/         # CaptureBackend trait, PipeWire/ashpd, Hyprland IPC, audio, Win/macOS backends
│   ├── frameline-render/          # Unified wgpu + WGSL studio compositor (wallpaper blur, erf shadow, motion blur, cursor, HUD)
│   ├── frameline-encode/          # Hardware-first FFmpeg streaming encoder/decoder + 2-pass GIF + ffprobe
│   └── frameline-cli/             # Headless CLI (`probe`, `capture`, `inspect`, `render`, `spike`)
├── apps/desktop/                  # Tauri 2 + React/Tailwind/Radix/WebGL2 Studio & Recorder Deck
├── benchmarks/                    # Reproducible benchmark suite (`run.sh` -> `results.json`)
├── media/launch-video/            # Remotion + Remocn launch motion video fed by benchmarks/results.json
├── scripts/install-local.sh       # Local XDG desktop launcher + CLI installer
└── .github/workflows/
    ├── ci.yml                     # Multiplatform CI (Linux Lavapipe, Windows DXGI, macOS ScreenCaptureKit)
    └── release.yml                # Tag-triggered multiplatform GitHub Releases (.deb, .AppImage, .tar.gz, .msi, .dmg)
```

### Development & Verification
```bash
# Rust workspace lints & unit/GPU tests (zero unwrap/expect in production)
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Tauri 2 backend & React/TypeScript frontend checks
(cd apps/desktop/src-tauri && cargo clippy --all-targets -- -D warnings && cargo test)
(cd apps/desktop && pnpm exec tsc --noEmit && pnpm build)

# Reproducible benchmark suite
./benchmarks/run.sh
```

---

## 📄 License

Dual-licensed under **MIT** or **Apache-2.0** at your option. See [LICENSE](LICENSE).
