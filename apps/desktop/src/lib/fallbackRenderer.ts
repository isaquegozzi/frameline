import {
  GRADIENT_PRESETS,
  type Project,
  type SpringPreset,
  type ZoomBlock,
} from "@/types/project";
import { clamp, rgbaToCss } from "@/lib/utils";

interface CursorSample {
  x: number;
  y: number;
  vx: number;
  rippleProgress: number;
  clickX: number;
  clickY: number;
  idleMs: number;
}

interface CameraEval {
  centerX: number;
  centerY: number;
  viewW: number;
  viewH: number;
  scale: number;
}

/** Compute the inner padded screen frame rectangle in output canvas coordinates. */
export function computeInnerFrameRect(
  canvasW: number,
  canvasH: number,
  srcW: number,
  srcH: number,
  paddingFrac: number,
): { x: number; y: number; w: number; h: number } {
  const pad = clamp(paddingFrac, 0, 0.25) * Math.min(canvasW, canvasH);
  const availW = Math.max(16, canvasW - pad * 2);
  const availH = Math.max(16, canvasH - pad * 2);
  const srcAr = Math.max(srcW, 1) / Math.max(srcH, 1);
  const availAr = availW / availH;

  let w = availW;
  let h = availH;
  if (availAr > srcAr) {
    w = availH * srcAr;
  } else {
    h = availW / srcAr;
  }
  return {
    x: (canvasW - w) * 0.5,
    y: (canvasH - h) * 0.5,
    w,
    h,
  };
}

function easeOutQuint(t: number): number {
  const inv = 1 - clamp(t, 0, 1);
  return 1 - inv * inv * inv * inv * inv;
}

function presetTransitionMs(preset: SpringPreset): number {
  switch (preset) {
    case "snappy":
      return 260;
    case "cinematic":
      return 480;
    case "smooth":
    default:
      return 360;
  }
}

/** Deterministic smooth cursor path for offline studio preview. */
export function sampleDemoCursor(tMs: number, durationMs: number): CursorSample {
  const dur = Math.max(durationMs, 1000);
  const u = clamp(tMs / dur, 0, 1);

  const waypoints: { u: number; x: number; y: number }[] = [
    { u: 0.0, x: 0.22, y: 0.52 },
    { u: 0.16, x: 0.72, y: 0.28 },
    { u: 0.28, x: 0.75, y: 0.26 },
    { u: 0.48, x: 0.73, y: 0.30 },
    { u: 0.62, x: 0.34, y: 0.62 },
    { u: 0.84, x: 0.36, y: 0.60 },
    { u: 1.0, x: 0.54, y: 0.46 },
  ];

  let x = waypoints[0].x;
  let y = waypoints[0].y;
  let vx = 0;

  for (let i = 0; i < waypoints.length - 1; i++) {
    const a = waypoints[i];
    const b = waypoints[i + 1];
    if (u >= a.u && u <= b.u) {
      const span = Math.max(b.u - a.u, 1e-4);
      const local = clamp((u - a.u) / span, 0, 1);
      const s = local * local * (3 - 2 * local);
      x = a.x + (b.x - a.x) * s;
      y = a.y + (b.y - a.y) * s;
      const ds = 6 * local * (1 - local);
      vx = ((b.x - a.x) * ds) / (span * (dur / 1000));
      break;
    }
  }

  const clickTimes = [
    { tMs: dur * 0.25, x: 0.74, y: 0.27 },
    { tMs: dur * 0.37, x: 0.74, y: 0.28 },
    { tMs: dur * 0.69, x: 0.35, y: 0.61 },
  ];

  let rippleProgress = 0;
  let clickX = x;
  let clickY = y;
  for (const c of clickTimes) {
    const dt = tMs - c.tMs;
    if (dt >= 0 && dt <= 360) {
      rippleProgress = clamp(dt / 360, 0.001, 1);
      clickX = c.x;
      clickY = c.y;
      break;
    }
  }

  const speed = Math.abs(vx);
  const idleMs = speed < 0.03 ? 1200 : 0;

  return { x, y, vx, rippleProgress, clickX, clickY, idleMs };
}

/** Evaluate virtual camera crop rectangle at timestamp `tMs` with strict UV clamping. */
export function evaluateCameraAt(
  project: Project,
  tMs: number,
  cursor: CursorSample,
): CameraEval {
  const tNs = tMs * 1_000_000;
  let activeBlock: ZoomBlock | null = null;
  let bestWeight = 0;

  for (const blk of project.timeline.zoom_blocks) {
    const transMs = presetTransitionMs(blk.preset);
    const transNs = transMs * 1_000_000;
    if (tNs >= blk.start_ns && tNs <= blk.end_ns + transNs) {
      let w = 0;
      if (tNs <= blk.end_ns) {
        const enter = clamp((tNs - blk.start_ns) / Math.max(transNs, 1), 0, 1);
        w = easeOutQuint(enter);
      } else {
        const exit = clamp((tNs - blk.end_ns) / Math.max(transNs, 1), 0, 1);
        w = 1 - easeOutQuint(exit);
      }
      if (w > bestWeight) {
        bestWeight = w;
        activeBlock = blk;
      }
    }
  }

  if (!activeBlock || bestWeight <= 0.001) {
    return { centerX: 0.5, centerY: 0.5, viewW: 1, viewH: 1, scale: 1 };
  }

  const targetScale = clamp(activeBlock.scale, 1, 4);
  const scale = 1 + (targetScale - 1) * bestWeight;
  const viewW = 1 / scale;
  const viewH = 1 / scale;

  const targetX =
    activeBlock.target.mode === "fixed" ? activeBlock.target.x : cursor.x;
  const targetY =
    activeBlock.target.mode === "fixed" ? activeBlock.target.y : cursor.y;

  const rawCx = 0.5 + (targetX - 0.5) * bestWeight;
  const rawCy = 0.5 + (targetY - 0.5) * bestWeight;

  const centerX = clamp(rawCx, viewW * 0.5, 1 - viewW * 0.5);
  const centerY = clamp(rawCy, viewH * 0.5, 1 - viewH * 0.5);

  return { centerX, centerY, viewW, viewH, scale };
}

function roundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
) {
  const rad = clamp(r, 0, Math.min(w, h) * 0.5);
  ctx.beginPath();
  ctx.moveTo(x + rad, y);
  ctx.arcTo(x + w, y, x + w, y + h, rad);
  ctx.arcTo(x + w, y + h, x, y + h, rad);
  ctx.arcTo(x, y + h, x, y, rad);
  ctx.arcTo(x, y, x + w, y, rad);
  ctx.closePath();
}

function drawBackdrop(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  project: Project,
) {
  const bg = project.canvas.background;
  if (bg.type === "solid") {
    ctx.fillStyle = rgbaToCss(bg.rgba);
    ctx.fillRect(0, 0, w, h);
    return;
  }

  if (bg.type === "wallpaper") {
    // Rich architectural dark-studio backdrop simulation for custom wallpaper mode
    const grad = ctx.createLinearGradient(0, 0, w, h);
    grad.addColorStop(0, "#10141C");
    grad.addColorStop(0.5, "#1C2430");
    grad.addColorStop(1, "#0E1117");
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, w, h);

    ctx.save();
    const blur = clamp(bg.blur_px, 0, 32) * (w / Math.max(project.canvas.output_width, 1));
    if (blur > 0.5) {
      ctx.filter = `blur(${blur.toFixed(1)}px)`;
    }
    ctx.fillStyle = "rgba(183, 206, 251, 0.12)";
    ctx.beginPath();
    ctx.ellipse(w * 0.25, h * 0.25, w * 0.34, h * 0.28, -0.3, 0, Math.PI * 2);
    ctx.fill();
    ctx.fillStyle = "rgba(233, 196, 120, 0.08)";
    ctx.beginPath();
    ctx.ellipse(w * 0.78, h * 0.74, w * 0.3, h * 0.26, 0.2, 0, Math.PI * 2);
    ctx.fill();
    ctx.restore();
    return;
  }

  const preset =
    GRADIENT_PRESETS.find((g) => g.id === bg.preset) ?? GRADIENT_PRESETS[2];
  const dx = Math.cos(preset.angleRad);
  const dy = Math.sin(preset.angleRad);
  const cx = w * 0.5;
  const cy = h * 0.5;
  const span = Math.hypot(w, h) * 0.5;
  const grad = ctx.createLinearGradient(
    cx - dx * span,
    cy - dy * span,
    cx + dx * span,
    cy + dy * span,
  );
  grad.addColorStop(0, rgbaToCss(preset.stopA));
  grad.addColorStop(0.5, rgbaToCss(preset.stopB));
  grad.addColorStop(1, rgbaToCss(preset.stopC));
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, w, h);

  // Upper-left soft studio key-light highlight matching studio_composite.wgsl
  const glow = ctx.createRadialGradient(
    w * 0.24,
    h * 0.18,
    0,
    w * 0.24,
    h * 0.18,
    Math.max(w, h) * 0.6,
  );
  glow.addColorStop(0, "rgba(255, 255, 255, 0.09)");
  glow.addColorStop(1, "rgba(255, 255, 255, 0)");
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, w, h);
}

/** Draws a crisp architectural developer app mockup representing the captured desktop screen. */
function drawCapturedScreenMockup(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  tMs: number,
  durationMs: number,
) {
  const u = clamp(tMs / Math.max(durationMs, 1), 0, 1);
  const clickActive = u >= 0.24 && u <= 0.45;
  const panelActive = u >= 0.66 && u <= 0.88;

  // Base window surface
  ctx.fillStyle = "#0F1116";
  ctx.fillRect(0, 0, w, h);

  // Subtle top window chrome
  const titleH = h * 0.068;
  ctx.fillStyle = "#151821";
  ctx.fillRect(0, 0, w, titleH);
  ctx.fillStyle = "rgba(255, 255, 255, 0.07)";
  ctx.fillRect(0, titleH - 1, w, 1);

  // Window traffic-light monochrome dots
  const dotY = titleH * 0.5;
  const dotR = Math.max(3, h * 0.009);
  for (let i = 0; i < 3; i++) {
    ctx.fillStyle = i === 0 ? "rgba(255,255,255,0.28)" : "rgba(255,255,255,0.14)";
    ctx.beginPath();
    ctx.arc(w * 0.025 + i * dotR * 3.1, dotY, dotR, 0, Math.PI * 2);
    ctx.fill();
  }

  // Centered command bar pill in mockup window
  const cmdW = w * 0.28;
  const cmdH = titleH * 0.54;
  roundedRectPath(ctx, (w - cmdW) * 0.5, (titleH - cmdH) * 0.5, cmdW, cmdH, 6);
  ctx.fillStyle = "#0C0E13";
  ctx.fill();
  ctx.strokeStyle = "rgba(255, 255, 255, 0.08)";
  ctx.lineWidth = 1;
  ctx.stroke();

  ctx.fillStyle = "#858D9D";
  ctx.font = `500 ${Math.max(10, Math.round(h * 0.022))}px "Instrument Sans Variable", sans-serif`;
  ctx.textBaseline = "middle";
  ctx.fillText("frameline-core  /  crates  /  render.rs", (w - cmdW) * 0.5 + 12, dotY + 0.5);

  // Left sidebar inside simulated app
  const sideW = w * 0.19;
  ctx.fillStyle = "#12151C";
  ctx.fillRect(0, titleH, sideW, h - titleH);
  ctx.fillStyle = "rgba(255, 255, 255, 0.06)";
  ctx.fillRect(sideW - 1, titleH, 1, h - titleH);

  const navItems = [
    "Overview",
    "Pipeline",
    "Shaders",
    "Telemetry",
    "Encoders",
    "Benchmarks",
  ];
  ctx.font = `500 ${Math.max(10, Math.round(h * 0.023))}px "Instrument Sans Variable", sans-serif`;
  navItems.forEach((label, idx) => {
    const rowY = titleH + h * 0.055 + idx * h * 0.064;
    const isActive = idx === 1;
    if (isActive) {
      roundedRectPath(ctx, w * 0.015, rowY - h * 0.022, sideW - w * 0.03, h * 0.046, 6);
      ctx.fillStyle = "rgba(255, 255, 255, 0.08)";
      ctx.fill();
    }
    ctx.fillStyle = isActive ? "#F2F4F8" : "#858D9D";
    ctx.fillText(label, w * 0.032, rowY);
  });

  // Main workspace content inside simulated screen
  const mainX = sideW + w * 0.035;
  const mainW = w - mainX - w * 0.035;

  // Header row + primary action button in upper-right quadrant (target of click #1)
  ctx.fillStyle = "#F2F4F8";
  ctx.font = `600 ${Math.max(13, Math.round(h * 0.038))}px "Instrument Sans Variable", sans-serif`;
  ctx.fillText("Render Pipeline", mainX, titleH + h * 0.075);

  ctx.fillStyle = "#858D9D";
  ctx.font = `400 ${Math.max(10, Math.round(h * 0.022))}px "Instrument Sans Variable", sans-serif`;
  ctx.fillText("wgpu Vulkan 1.4  ·  60.0 fps lock  ·  h264_nvenc", mainX, titleH + h * 0.12);

  // Target button at ~ (0.74, 0.27)
  const btnW = w * 0.155;
  const btnH = h * 0.066;
  const btnX = w * 0.67;
  const btnY = h * 0.235;
  roundedRectPath(ctx, btnX, btnY, btnW, btnH, 8);
  ctx.fillStyle = clickActive ? "#FFFFFF" : "#E5E9F0";
  ctx.fill();
  ctx.fillStyle = "#0B0C0E";
  ctx.font = `600 ${Math.max(10, Math.round(h * 0.023))}px "Instrument Sans Variable", sans-serif`;
  ctx.fillText(clickActive ? "Deploy Active" : "Run Pipeline", btnX + btnW * 0.18, btnY + btnH * 0.52);

  // 3 clean monochrome telemetry KPI cards
  const cardTop = h * 0.34;
  const cardGap = w * 0.018;
  const cardW = (mainW - cardGap * 2) / 3;
  const cardH = h * 0.165;
  const kpis = [
    { label: "Frame Time", val: "1.42 ms", sub: "RTX 3060 Vulkan" },
    { label: "Encode Speed", val: "154 fps", sub: "2.57x realtime" },
    { label: "Idle Memory", val: "84 MB", sub: "Native WebView" },
  ];

  kpis.forEach((k, i) => {
    const cx = mainX + i * (cardW + cardGap);
    roundedRectPath(ctx, cx, cardTop, cardW, cardH, 10);
    ctx.fillStyle = "#141820";
    ctx.fill();
    ctx.strokeStyle =
      i === 2 && clickActive
        ? "rgba(232, 164, 76, 0.42)"
        : "rgba(255, 255, 255, 0.07)";
    ctx.lineWidth = 1;
    ctx.stroke();

    ctx.fillStyle = "#858D9D";
    ctx.font = `500 ${Math.max(9, Math.round(h * 0.02))}px "Instrument Sans Variable", sans-serif`;
    ctx.fillText(k.label, cx + cardW * 0.08, cardTop + cardH * 0.26);

    ctx.fillStyle = "#F2F4F8";
    ctx.font = `600 ${Math.max(13, Math.round(h * 0.042))}px "IBM Plex Mono", monospace`;
    ctx.fillText(k.val, cx + cardW * 0.08, cardTop + cardH * 0.58);

    ctx.fillStyle = "#6C7485";
    ctx.font = `400 ${Math.max(9, Math.round(h * 0.018))}px "Instrument Sans Variable", sans-serif`;
    ctx.fillText(k.sub, cx + cardW * 0.08, cardTop + cardH * 0.83);
  });

  // Lower code / timeline preview card (target of click #2 around (0.35, 0.61))
  const lowerY = h * 0.545;
  const lowerH = h * 0.37;
  roundedRectPath(ctx, mainX, lowerY, mainW, lowerH, 10);
  ctx.fillStyle = "#12151C";
  ctx.fill();
  ctx.strokeStyle = panelActive
    ? "rgba(232, 164, 76, 0.38)"
    : "rgba(255, 255, 255, 0.07)";
  ctx.lineWidth = 1;
  ctx.stroke();

  const codeLines = [
    "01  let params = SpringParams::from_preset(SpringPreset::Smooth);",
    "02  let cam = camera.evaluate_at(t_ns, &cursor, &project.timeline);",
    "03  let uniforms = StudioUniforms::from_frame(&project, cam, cursor);",
    "04  compositor.render_pass(&mut encoder, &source_tex, &uniforms);",
    "05  stream.write_frame_rgba(&frame_buffer)?; // 60fps zero-copy pipe",
  ];
  ctx.font = `400 ${Math.max(10, Math.round(h * 0.023))}px "IBM Plex Mono", monospace`;
  codeLines.forEach((line, idx) => {
    const ly = lowerY + lowerH * 0.18 + idx * lowerH * 0.165;
    if (idx === 1 && panelActive) {
      roundedRectPath(ctx, mainX + 10, ly - lowerH * 0.07, mainW - 20, lowerH * 0.145, 5);
      ctx.fillStyle = "rgba(232, 164, 76, 0.12)";
      ctx.fill();
    }
    ctx.fillStyle = idx === 1 ? "#F2C27B" : "#A6A39B";
    ctx.fillText(line, mainX + 20, ly);
  });
}

function drawCursorAndRipple(
  ctx: CanvasRenderingContext2D,
  frame: { x: number; y: number; w: number; h: number },
  cam: CameraEval,
  cursor: CursorSample,
  project: Project,
  resScale: number,
) {
  if (!project.cursor.enabled) return;

  const toOutPx = (sx: number, sy: number) => ({
    px: frame.x + (0.5 + (sx - cam.centerX) / Math.max(cam.viewW, 1e-4)) * frame.w,
    py: frame.y + (0.5 + (sy - cam.centerY) / Math.max(cam.viewH, 1e-4)) * frame.h,
  });

  // Click ripple ring
  if (project.cursor.click_ripple && cursor.rippleProgress > 0) {
    const { px, py } = toOutPx(cursor.clickX, cursor.clickY);
    const p = cursor.rippleProgress;
    const inv = 1 - p;
    const easeOut = 1 - inv * inv * inv;
    const radius = (6 + 22 * easeOut) * project.cursor.scale * resScale;
    const alpha = Math.min(1, p / 0.08) * inv * inv * 0.62;

    ctx.save();
    ctx.beginPath();
    ctx.arc(px, py, radius, 0, Math.PI * 2);
    ctx.fillStyle = `rgba(255, 255, 255, ${(alpha * 0.16).toFixed(3)})`;
    ctx.fill();
    ctx.strokeStyle = `rgba(255, 255, 255, ${alpha.toFixed(3)})`;
    ctx.lineWidth = Math.max(1.2, (2 - easeOut) * resScale);
    ctx.stroke();
    ctx.restore();
  }

  // Vector HiDPI Cursor
  const { px, py } = toOutPx(cursor.x, cursor.y);
  const scalePx = project.cursor.scale * resScale;
  const tilt = project.cursor.velocity_tilt
    ? clamp(cursor.vx * 0.14, -0.21, 0.21)
    : 0;

  ctx.save();
  ctx.translate(px, py);
  ctx.rotate(tilt);

  if (project.cursor.style === "minimal_dot") {
    const r = 6.8 * scalePx;
    ctx.shadowColor = "rgba(0, 0, 0, 0.45)";
    ctx.shadowBlur = 6 * resScale;
    ctx.shadowOffsetY = 2 * resScale;
    ctx.beginPath();
    ctx.arc(0, 0, r, 0, Math.PI * 2);
    ctx.fillStyle = "rgba(18, 20, 24, 0.86)";
    ctx.fill();
    ctx.strokeStyle = "#FFFFFF";
    ctx.lineWidth = Math.max(1.5, 1.8 * resScale);
    ctx.stroke();
    ctx.restore();
    return;
  }

  // Exact arrow vertices matching studio_composite.wgsl sd_cursor_arrow
  const pts: [number, number][] = [
    [0.0, 0.0],
    [0.0, 18.2],
    [4.6, 14.0],
    [8.1, 21.6],
    [10.9, 20.3],
    [7.4, 12.8],
    [13.4, 12.6],
  ];

  ctx.beginPath();
  pts.forEach(([vx, vy], idx) => {
    const x = vx * scalePx;
    const y = vy * scalePx;
    if (idx === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  });
  ctx.closePath();

  ctx.shadowColor = "rgba(0, 0, 0, 0.48)";
  ctx.shadowBlur = 5 * resScale;
  ctx.shadowOffsetX = 1 * resScale;
  ctx.shadowOffsetY = 2.5 * resScale;

  if (project.cursor.style === "high_contrast") {
    ctx.fillStyle = "#FFFFFF";
    ctx.strokeStyle = "#0D1016";
    ctx.lineWidth = Math.max(1.8, 2.2 * resScale);
    ctx.lineJoin = "round";
    ctx.stroke();
    ctx.fill();
  } else {
    ctx.fillStyle = "#121418";
    ctx.strokeStyle = "#FFFFFF";
    ctx.lineWidth = Math.max(1.6, 1.8 * resScale);
    ctx.lineJoin = "round";
    ctx.stroke();
    ctx.fill();
  }
  ctx.restore();
}

/** Deterministic Canvas2D Studio renderer matching studio_composite.wgsl visual layers. */
export function renderFallbackStudioFrame(
  ctx: CanvasRenderingContext2D,
  canvasW: number,
  canvasH: number,
  project: Project,
  tMs: number,
): void {
  const durationMs = Math.max(project.source.duration_ns / 1_000_000, 1000);
  const resScale = canvasW / Math.max(project.canvas.output_width, 1);

  ctx.save();
  ctx.clearRect(0, 0, canvasW, canvasH);

  // Layer 1: Studio Backdrop
  drawBackdrop(ctx, canvasW, canvasH, project);

  // Inner Frame Geometry
  const frame = computeInnerFrameRect(
    canvasW,
    canvasH,
    project.source.width,
    project.source.height,
    project.canvas.padding,
  );
  const cornerRadius = project.canvas.corner_radius_px * resScale;

  // Layer 2: Soft Studio Drop Shadow
  if (project.canvas.shadow_opacity > 0.005) {
    ctx.save();
    roundedRectPath(ctx, frame.x, frame.y, frame.w, frame.h, cornerRadius);
    ctx.shadowColor = `rgba(3, 4, 8, ${clamp(project.canvas.shadow_opacity, 0, 1).toFixed(3)})`;
    ctx.shadowBlur = Math.max(0, project.canvas.shadow_blur_px * resScale);
    ctx.shadowOffsetX = 0;
    ctx.shadowOffsetY = project.canvas.shadow_offset_y_px * resScale;
    ctx.fillStyle = "#0F1116";
    ctx.fill();
    ctx.restore();
  }

  // Evaluate camera & cursor
  const cursor = sampleDemoCursor(tMs, durationMs);
  const cam = evaluateCameraAt(project, tMs, cursor);

  // Layer 3: Clipped Rounded Screen Content + Virtual Camera Transform
  ctx.save();
  roundedRectPath(ctx, frame.x, frame.y, frame.w, frame.h, cornerRadius);
  ctx.clip();

  ctx.save();
  const scaleX = 1 / Math.max(cam.viewW, 1e-4);
  const scaleY = 1 / Math.max(cam.viewH, 1e-4);
  const offsetX = frame.x + frame.w * (0.5 - cam.centerX * scaleX);
  const offsetY = frame.y + frame.h * (0.5 - cam.centerY * scaleY);
  ctx.translate(offsetX, offsetY);
  ctx.scale(scaleX, scaleY);
  drawCapturedScreenMockup(ctx, frame.w, frame.h, tMs, durationMs);
  ctx.restore();

  // Layer 4 & 5: Vector Cursor + Click Ripple clipped cleanly to rounded screen bounds
  drawCursorAndRipple(ctx, frame, cam, cursor, project, resScale);

  // Crisp 1px Hairline Inset Border
  if (project.canvas.inset_border_opacity > 0.005) {
    roundedRectPath(
      ctx,
      frame.x + 0.5,
      frame.y + 0.5,
      frame.w - 1,
      frame.h - 1,
      Math.max(0, cornerRadius - 0.5),
    );
    ctx.strokeStyle = `rgba(255, 255, 255, ${clamp(project.canvas.inset_border_opacity, 0, 1).toFixed(3)})`;
    ctx.lineWidth = 1;
    ctx.stroke();
  }

  ctx.restore();
  ctx.restore();
}
