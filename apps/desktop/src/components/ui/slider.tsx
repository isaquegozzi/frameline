import * as React from "react";
import { cn } from "@/lib/utils";

export interface StudioSliderProps {
  id?: string;
  label: string;
  ariaLabel?: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  defaultValue: number;
  formatValue: (value: number) => string;
  onChange: (value: number) => void;
  disabled?: boolean;
  className?: string;
  compact?: boolean;
}

/**
 * Tactile native <input type="range"> fader styled per Modern Web Guidance:
 * - appearance: none + separated WebKit & Firefox pseudo-element rules
 * - dynamically synced --attr-min / --attr-max / --control-value properties
 * - 40px click/touch hit area with Cinema Tungsten active fill & brushed steel knob
 * - recessed IBM Plex Mono tabular-nums readout pill (double-click resets to default)
 */
export function StudioSlider({
  id,
  label,
  ariaLabel,
  value,
  min,
  max,
  step = 1,
  defaultValue,
  formatValue,
  onChange,
  disabled = false,
  className,
  compact = false,
}: StudioSliderProps) {
  const autoId = React.useId();
  const inputId = id ?? autoId;
  const formatted = formatValue(value);
  const accessibleName = ariaLabel ?? label;
  const isModified = Math.abs(value - defaultValue) > step * 0.25;

  const handleReset = React.useCallback(() => {
    if (!disabled) {
      onChange(defaultValue);
    }
  }, [defaultValue, disabled, onChange]);

  const sliderStyle = {
    "--attr-min": String(min),
    "--attr-max": String(max),
    "--control-value": String(value),
  } as React.CSSProperties;

  return (
    <div className={cn("flex flex-col", compact ? "gap-0" : "gap-0.5", className)}>
      <div className="flex items-center justify-between gap-2 -mb-2 relative z-10 pointer-events-none">
        <label
          htmlFor={inputId}
          className="text-[12px] font-medium text-[var(--ink-secondary)] pointer-events-auto cursor-pointer"
          onDoubleClick={handleReset}
          title="Double-click to reset to default"
        >
          {label}
        </label>
        <button
          type="button"
          onDoubleClick={handleReset}
          disabled={disabled}
          title="Double-click to reset to default"
          aria-label={`${formatted} — double-click to reset ${accessibleName} to default`}
          className={cn(
            "tabular-mono text-[11px] font-medium min-h-[24px] min-w-[24px] inline-flex items-center justify-center px-1.5 py-0.5 rounded-[var(--radius-xs)] pointer-events-auto cursor-pointer",
            "bg-[var(--well-inset)] shadow-[inset_0_1px_2px_rgba(0,0,0,0.68)] border",
            "focus-ring transition-[color,border-color] duration-150",
            isModified
              ? "text-[var(--ink-primary)] border-[var(--tungsten-border)]"
              : "text-[var(--ink-muted)] border-[var(--hairline-subtle)] hover:text-[var(--ink-secondary)] hover:border-[var(--hairline-default)]",
          )}
        >
          {formatted}
        </button>
      </div>
      <input
        id={inputId}
        type="range"
        className="studio-slider"
        min={min}
        max={max}
        step={step}
        value={value}
        disabled={disabled}
        style={sliderStyle}
        aria-label={accessibleName}
        aria-valuetext={formatted}
        onChange={(e) => onChange(Number(e.currentTarget.value))}
        onDoubleClick={handleReset}
      />
    </div>
  );
}
