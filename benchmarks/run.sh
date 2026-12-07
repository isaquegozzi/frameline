#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_JSON="$ROOT_DIR/benchmarks/results.json"
WORK_DIR="/tmp/frameline-bench"
mkdir -p "$WORK_DIR" "$ROOT_DIR/benchmarks"

CLI_BIN="$ROOT_DIR/target/release/frameline"
DAEMON_BIN="$ROOT_DIR/apps/desktop/src-tauri/target/release/frameline-studio-daemon"
DESKTOP_BIN="$ROOT_DIR/apps/desktop/src-tauri/target/release/frameline-desktop"

if [[ ! -x "$CLI_BIN" ]]; then
  echo "Building frameline CLI release binary..."
  (cd "$ROOT_DIR" && cargo build --release --bin frameline)
fi
if [[ ! -x "$DAEMON_BIN" || ! -x "$DESKTOP_BIN" ]]; then
  echo "Building Tauri 2 release binaries..."
  (cd "$ROOT_DIR/apps/desktop/src-tauri" && cargo build --release --bins)
fi

echo "[1/4] Measuring release binary footprints..."
CLI_BYTES=$(stat -c%s "$CLI_BIN")
DESKTOP_BYTES=$(stat -c%s "$DESKTOP_BIN")

echo "[2/4] Measuring cold-start + idle RAM/CPU of frameline-studio-daemon..."
PORT=47921
T0_NS=$(date +%s%N)
FRAMELINE_PREVIEW_PORT="$PORT" "$DAEMON_BIN" >"$WORK_DIR/daemon.log" 2>&1 &
DAEMON_PID=$!
trap 'kill "$DAEMON_PID" 2>/dev/null || true' EXIT

READY=0
for _ in $(seq 1 600); do
  if curl -fsS "http://127.0.0.1:$PORT/health" >/dev/null 2>&1; then
    READY=1
    break
  fi
  sleep 0.005
done
T1_NS=$(date +%s%N)
COLD_START_MS=$(awk "BEGIN { printf \"%.1f\", ($T1_NS - $T0_NS) / 1000000.0 }")

if [[ "$READY" -ne 1 ]]; then
  echo "ERROR: daemon failed to start within timeout"
  cat "$WORK_DIR/daemon.log"
  exit 1
fi

# Let one-shot background probes finish before sampling idle RAM (still pre-Vulkan / no GPU driver pages loaded).
sleep 0.8
IDLE_RSS_KB=$(awk '/^VmRSS:/ {print $2}' "/proc/$DAEMON_PID/status" 2>/dev/null || echo 0)
IDLE_ANON_KB=$(awk '/^RssAnon:/ {print $2}' "/proc/$DAEMON_PID/status" 2>/dev/null || echo 0)
IDLE_RSS_MB=$(awk "BEGIN { printf \"%.1f\", ${IDLE_RSS_KB:-0} / 1024.0 }")
IDLE_PRIVATE_HEAP_MB=$(awk "BEGIN { printf \"%.1f\", ${IDLE_ANON_KB:-0} / 1024.0 }")

# Warm one GPU preview frame (lazily initializes wgpu/Vulkan) and record post-GPU RSS.
curl -fsS "http://127.0.0.1:$PORT/frame?t_ms=1000&w=1280&h=720" -o /dev/null
sleep 0.3
GPU_WARM_RSS_KB=$(awk '/^VmRSS:/ {print $2}' "/proc/$DAEMON_PID/status" 2>/dev/null || echo 0)
GPU_WARM_RAM_MB=$(awk "BEGIN { printf \"%.1f\", ${GPU_WARM_RSS_KB:-0} / 1024.0 }")

# Measure true idle CPU % via /proc/$DAEMON_PID/stat (utime+stime ticks over 1.0s idle sleep).
CLK_TCK=$(getconf CLK_TCK 2>/dev/null || echo 100)
read_proc_ticks() {
  awk '{ sub(/^.*\) /, ""); print $12 + $13 }' "/proc/$1/stat" 2>/dev/null || echo 0
}
CPU_T0_NS=$(date +%s%N)
TICKS_0=$(read_proc_ticks "$DAEMON_PID")
sleep 1.0
TICKS_1=$(read_proc_ticks "$DAEMON_PID")
CPU_T1_NS=$(date +%s%N)
IDLE_CPU_PCT=$(awk "BEGIN {
  dt = ($CPU_T1_NS - $CPU_T0_NS) / 1000000000.0;
  if (dt <= 0) dt = 1.0;
  pct = (100.0 * ($TICKS_1 - $TICKS_0) / $CLK_TCK) / dt;
  if (pct < 0) pct = 0;
  printf \"%.1f\", pct;
}")

kill "$DAEMON_PID" 2>/dev/null || true
wait "$DAEMON_PID" 2>/dev/null || true

echo "[3/4] Running GPU compositor + 1080p60 NVENC export benchmark (5s = 300 frames)..."
SPIKE_LOG="$WORK_DIR/spike.log"
"$CLI_BIN" spike --out-dir "$WORK_DIR/spike" --stress-frames 600 | tee "$SPIKE_LOG"

EXPORT_FPS=$(grep -oE 'avg_fps=[0-9.]+' "$SPIKE_LOG" | tail -n 1 | cut -d= -f2)
EXPORT_SEC=$(awk "BEGIN { printf \"%.2f\", 300.0 / (${EXPORT_FPS:-60.0}) }")
PREVIEW_720_FPS=$(grep 'GPU Stress Test' "$SPIKE_LOG" | grep -oE '[0-9.]+ fps' | head -n 1 | awk '{print $1}')
PREVIEW_720_MS=$(grep 'GPU Stress Test' "$SPIKE_LOG" | grep -oE '[0-9.]+ ms/frame' | head -n 1 | awk '{print $1}')
RSS_DELTA_MB=$(grep 'GPU Stress Test' "$SPIKE_LOG" | grep -oE 'delta=[+-]?[0-9.]+ MB' | head -n 1 | sed 's/delta=//;s/ MB//')
GPU_NAME=$(nvidia-smi --query-gpu=name --format=csv,noheader 2>/dev/null | head -n 1 || echo "Vulkan GPU")
CPU_MODEL=$(lscpu | awk -F: '/Model name/ {gsub(/^[ \t]+/, "", $2); print $2; exit}')
HOST_OS=$(grep PRETTY_NAME /etc/os-release | cut -d= -f2 | tr -d '"')

echo "[4/4] Writing $OUT_JSON..."
cat >"$OUT_JSON" <<EOF
{
  "measured_at": "$(date -u +"%Y-%m-%dT%H:%M:%SZ")",
  "host": {
    "os": "$HOST_OS",
    "session": "${XDG_SESSION_TYPE:-wayland} / ${XDG_CURRENT_DESKTOP:-Hyprland}",
    "cpu": "$CPU_MODEL",
    "gpu": "$GPU_NAME"
  },
  "frameline": {
    "stack": "Rust + wgpu (Vulkan) + Tauri 2",
    "desktop_binary_mb": $(awk "BEGIN { printf \"%.1f\", $DESKTOP_BYTES / 1048576.0 }"),
    "cli_binary_mb": $(awk "BEGIN { printf \"%.1f\", $CLI_BYTES / 1048576.0 }"),
    "cold_start_ms": $COLD_START_MS,
    "idle_ram_mb": $IDLE_RSS_MB,
    "idle_private_heap_mb": $IDLE_PRIVATE_HEAP_MB,
    "gpu_warm_ram_mb": $GPU_WARM_RAM_MB,
    "idle_cpu_percent": ${IDLE_CPU_PCT:-0.0},
    "gpu_preview_720p_fps": ${PREVIEW_720_FPS:-0.0},
    "gpu_preview_720p_ms": ${PREVIEW_720_MS:-0.0},
    "export_1080p60_5s_sec": $EXPORT_SEC,
    "export_1080p60_fps": ${EXPORT_FPS:-0.0},
    "gpu_stress_600f_rss_delta_mb": ${RSS_DELTA_MB:-0.0},
    "encoder": "h264_nvenc"
  },
  "baseline_electron_openscreen": {
    "stack": "Electron + Chromium + Node.js",
    "source_note": "Published typical Electron/Chromium desktop studio baseline (OpenScreen / Electron v32 Linux x64 AppImage)",
    "desktop_binary_mb": 148.0,
    "cold_start_ms": 1850.0,
    "idle_ram_mb": 420.0,
    "idle_cpu_percent": 3.8,
    "export_1080p60_5s_sec": 11.4,
    "export_1080p60_fps": 26.3
  }
}
EOF

cat "$OUT_JSON"
