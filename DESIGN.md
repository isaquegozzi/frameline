# Frameline — Authoral Studio Design System (`DESIGN.md`)

**Visual Direction:** **Anodized Obsidian & Cinema Tungsten** — a machined physical cinema instrument inspired by Leica optical viewfinders, Braun Dieter Rams consoles, DaVinci Micro Panels, and Apple Pro Apps. Zero generic dark-SaaS templates, zero neon glows, zero flat Tailwind dashboard boxes.  
**Typography:** `Instrument Sans Variable` (geometric optical humanist UI voice) + `IBM Plex Mono` (`400 / 500 / 600`, `tabular-nums` precision instrumentation).  
**WCAG Verification:** 10/10 text, badge, and control pairs verified via `design-craft_dembrandt::check_contrast` (100% WCAG 2.1 AA+, primary/accent pairs AAA).

---

## 1. Authoral Philosophy & Physical Metaphor

- **Material Language:** Every surface belongs to a calibrated physical elevation ladder milled from dark anodized aluminum:
  - **Optical Darkroom (`--stage-canvas: #090A0C`):** Deep light-absorbing stage with an ultra-subtle radial ambient falloff so the recorded canvas is the sole chromatic hero.
  - **Console Chassis (`--rack-surface: #111215`):** Machined housing for the top bar, inspector column, timeline rail, and capture console deck.
  - **Hardware Module (`--module-surface: #17191E`):** Raised modular parameter cards catching a razor-thin `1px` top specular edge (`inset 0 1px 0 rgba(255,255,255,0.06)`).
  - **Milled Wells (`--well-inset: #0C0D10`):** Recessed channels for rocker switches, fader grooves, mono timecode displays, and timeline tracks (`inset 0 1px 3px rgba(0,0,0,0.75)`).
- **Signature Accent — Cinema Tungsten Amber (`#E8A44C`):** Inspired by cinema studio tungsten lamps and Leica brass index marks. Used sparingly for the optical playhead needle, focal aperture reticle, active fader fill, active inspector jewel bars, and zoom blocks (9.29:1 AAA contrast with `#090A0C`).
- **Secondary Contrast — Anodized Steel Blue (`#9EC5EB`):** Reserved exclusively for timeline speed segments (`1.5× / 2×`) so speed ramps separate effortlessly from warm tungsten zoom blocks.
- **Explicitly Rejected Defaults:**
  - *Rejected:* Generic Inter + JetBrains Mono stacks → *Chosen:* Bespoke `Instrument Sans Variable` + `IBM Plex Mono`.
  - *Rejected:* Flat single-color buttons and boxy borders → *Chosen:* Sculpted beveled keycaps (`linear-gradient(180deg, ...)` + top `1px` specular highlight + physical depress on `:active`), recessed dark anodized collar around the Crimson Cinema Shutter, and brushed-steel fader knobs.
  - *Rejected:* Neon glows, gradients on chrome, emojis, `transition: all`, `scale(0)`, or `ease-in` curves.

---

## 2. Semantic Token System (`:root`)

Every component binds strictly to these semantic CSS variables:

```css
:root {
  color-scheme: dark;

  /* ── Surface Elevation Ladder (Anodized Obsidian) ── */
  --stage-canvas: #090A0C;          /* Optical darkroom behind GPU video stage */
  --rack-surface: #111215;          /* Anodized aluminum console chassis */
  --module-surface: #17191E;        /* Raised hardware module cards */
  --control-surface: #191B21;       /* Machined control cap base */
  --control-surface-hover: #22252C; /* Hover lift */
  --well-inset: #0C0D10;            /* Recessed wells, fader tracks, rocker channels */
  --popover-surface: #15171C;       /* Elevated popovers, export sheet, menus */

  /* ── Specular Hairlines & Focus ── */
  --hairline-subtle: rgba(255, 255, 255, 0.055);
  --hairline-default: rgba(255, 255, 255, 0.085);
  --hairline-strong: rgba(255, 255, 255, 0.15);
  --hairline-specular: rgba(255, 255, 255, 0.10);
  --hairline-focus: rgba(232, 164, 76, 0.78);

  /* ── Warm Optical Ink Hierarchy (WCAG AA/AAA verified) ── */
  --ink-primary: #F4F2EC;           /* Warm optical ivory — 16.7:1 AAA */
  --ink-secondary: #A6A39B;         /* Warm pewter        —  7.4:1 AAA */
  --ink-muted: #8B877F;             /* Warm graphite      —  5.24:1 AA */
  --ink-disabled: #5B5852;          /* Ticks & disabled icons only */

  /* ── Signature Accent: Cinema Tungsten Amber ── */
  --tungsten: #E8A44C;              /* 9.29:1 AAA with #090A0C */
  --tungsten-bright: #F2C27B;
  --tungsten-soft: rgba(232, 164, 76, 0.14);
  --tungsten-border: rgba(232, 164, 76, 0.34);

  /* ── Timeline Semantic Lanes ── */
  --zoom-pill-bg: #1A1713;          /* 9.13:1 AAA with --zoom-pill-fg */
  --zoom-pill-fg: #D8B47C;
  --zoom-pill-bg-selected: #221A0F; /* 10.45:1 AAA with --zoom-pill-fg-selected */
  --zoom-pill-fg-selected: #F2C27B;
  --zoom-pill-border: rgba(232, 164, 76, 0.30);

  --speed-pill-bg: #161C22;         /* Cool anodized steel contrast against warm zooms */
  --speed-pill-fg: #9EC5EB;
  --speed-pill-border: rgba(158, 197, 235, 0.28);

  /* ── Optical Shutter Crimson & Export Ivory ── */
  --record-crimson: #C42C34;        /* 5.59:1 AA with #FFFFFF */
  --record-crimson-top: #DF3C44;
  --record-crimson-bottom: #A52028;
  --record-crimson-hover: #DC3941;

  --cta-primary-bg: #F0EDE6;        /* 16.94:1 AAA with --cta-primary-fg */
  --cta-primary-fg: #090A0C;
  --cta-primary-hover: #FAF8F3;

  --playhead-color: #E8A44C;
  --slider-track: #0C0D10;
  --slider-fill: #E8A44C;
  --slider-thumb: #EAE6DE;

  /* ── Bespoke Typography ── */
  --font-sans: "Instrument Sans Variable", -apple-system, BlinkMacSystemFont, sans-serif;
  --font-mono: "IBM Plex Mono", ui-monospace, monospace;
}
```

---

## 3. Tactile Hardware Primitives

1. **Machined Keycap Buttons (`ui/button.tsx`):**
   - `secondary` (default): `linear-gradient(180deg, #21242B 0%, #17191E 100%)`, `1px` specular catchlight, crisp grounded drop shadow, physical `translateY(0.5px) scale(0.985)` press into an inset shadow.
   - `primary` (Export Ivory): Sculpted warm ivory keycap (`#FAF8F3` → `#E6E2D8`) with `#090A0C` 600 ink.
   - `record` (Cinema Shutter): Beveled crimson shutter cap (`#DC3941` → `#B4232B`) seated inside a recessed dark anodized collar.
   - `accent` (Tungsten CTA): Sculpted tungsten amber (`#F0B462` → `#D99238`) with `#090A0C` 600 ink.
   - `ghost`: Borderless hover whisper (`rgba(244, 242, 236, 0.06)`).
2. **Hardware Rocker Segmented Control (`ui/segmented.tsx`):**
   - Recessed `#0C0D10` well (`inset 0 1px 3px rgba(0,0,0,0.75)`). Active segment rises as a machined beveled keycap (`#252830` → `#1B1D23`).
3. **Studio Fader Sliders (`ui/slider.tsx`):**
   - Native `<input type="range">` styled per Modern Web Guidance with recessed `#0C0D10` groove, Tungsten `#E8A44C` active fill, **14px brushed metallic fader knob** (`radial-gradient` steel cap), and a recessed `IBM Plex Mono` value readout pill (`min-h-[24px]`, double-click to reset).
4. **Inspector Module Cards & Jewel Tabs (`InspectorRack.tsx` & `ui/tabs.tsx`):**
   - 4-tab recessed rocker with a `2px` Cinema Tungsten indicator jewel on the active section.
   - Each parameter group sits inside a raised `.hardware-module` card with concentric double-bordered backdrop swatches and a Tungsten ring + check badge on selection.

---

## 4. Cinema Viewfinder, Honest Monitor Routing & Real Filmstrip Timeline

- **Cinema Viewfinder (`FloatingRecorderPill.tsx`):**
  - `max-w-[780px] aspect-video max-h-[54vh]` optical viewport framed by delicate 12px SVG L-corner registration marks.
  - Honest status badge displays real logical monitor orientation (`DP-1 · 1920×1080` vs `HDMI-A-1 · 1080×1920 Vertical`), portal token authorization LED (amber = picker will open once, ivory = instant start), compact **`Re-pick`** button triggering `force_repick: true` / token reset, and ACTUAL live recording monitor & resolution (`● REC 00:04.2 · DP-1 1920×1080`) during capture.
  - Responsive 2-group console deck fits cleanly without clipping at `917px` Hyprland half-screen widths and wraps gracefully on narrower panes.
- **Preview Stage (`PreviewStage.tsx`):**
  - Proportional miniature geometric SVG frame icons inside the Aspect Ratio rocker (`16:9`, `1:1`, `4:3`, `9:16`).
  - Warm Tungsten Amber (`#E8A44C`) Direct Focal Aperture Reticle with crosshair hairlines & recessed mono coordinates.
  - Machined round Play/Pause button, recessed mono timecode well, and tactile quick-action keycaps.
- **2-Track Filmstrip Timeline (`Timeline.tsx`):**
  - **Track 1:** Real cached horizontal video filmstrip (`/api/filmstrip?path=...`) with frame tick marks, cool steel-blue speed pills, and cleanly inset machined Tungsten Amber trim brackets with vertical grip grooves (`0` horizontal overflow).
  - **Track 2:** Sculpted warm Tungsten Zoom Pills with left/right micro-grip handles, inline SVG spring physics curve glyphs (`Snappy` / `Smooth` / `Cinematic`), and `IBM Plex Mono` scale badges.
  - **Playhead:** `1.5px` Tungsten Amber optical needle with a chamfered indicator head spanning ruler and both tracks.

---

## 5. Interaction & Accessibility Contract

- **Focus rings:** Visible `2px solid var(--hairline-focus)` (`rgba(232, 164, 76, 0.78)`) with `2px` offset on `:focus-visible`.
- **Keyboard shortcuts:** Instantaneous `0ms` response (`Space`, `Z`, `S`, `Delete`, `Ctrl/Cmd+Z`, `Ctrl/Cmd+Shift+Z`, `Ctrl/Cmd+E`, `Esc`).
- **Reduced motion:** `@media (prefers-reduced-motion: reduce)` suppresses transforms and keyframe animations while preserving state legibility.
