export type PlaybackClockListener = (ms: number) => void;

/**
 * Lightweight zero-re-render playback clock.
 * Mutates `currentMs` and notifies imperative canvas / WebGL / DOM subscribers
 * directly at display refresh rate without triggering React tree reconciliation.
 */
export class PlaybackClock {
  private currentMs: number;
  private readonly listeners = new Set<PlaybackClockListener>();

  constructor(initialMs = 0) {
    this.currentMs = Number.isFinite(initialMs) ? Math.max(0, initialMs) : 0;
  }

  getMs(): number {
    return this.currentMs;
  }

  setMs(ms: number): void {
    const next = Number.isFinite(ms) ? Math.max(0, ms) : 0;
    if (next === this.currentMs) return;
    this.currentMs = next;
    for (const listener of this.listeners) {
      listener(next);
    }
  }

  subscribe(fn: PlaybackClockListener): () => void {
    this.listeners.add(fn);
    return () => {
      this.listeners.delete(fn);
    };
  }
}
