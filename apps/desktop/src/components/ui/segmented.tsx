import * as React from "react";
import { cn } from "@/lib/utils";

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  icon?: React.ReactNode;
}

export interface SegmentedControlProps<T extends string> {
  value: T;
  options: readonly SegmentedOption<T>[];
  onChange: (value: T) => void;
  ariaLabel: string;
  size?: "sm" | "md";
  fullWidth?: boolean;
  className?: string;
  optionClassName?: string;
}

export function SegmentedControl<T extends string>({
  value,
  options,
  onChange,
  ariaLabel,
  size = "sm",
  fullWidth = false,
  className,
  optionClassName,
}: SegmentedControlProps<T>) {
  return (
    <div
      role="radiogroup"
      aria-label={ariaLabel}
      className={cn(
        "hardware-well inline-flex items-center gap-0.5 p-[3px] rounded-[9px]",
        fullWidth && "w-full",
        className,
      )}
    >
      {options.map((opt) => {
        const selected = opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            role="radio"
            aria-checked={selected}
            onClick={() => onChange(opt.value)}
            className={cn(
              "inline-flex items-center justify-center gap-1.5 rounded-[6px] font-medium cursor-pointer select-none whitespace-nowrap",
              "pressable focus-ring border",
              fullWidth && "flex-1 min-w-0",
              size === "sm"
                ? "h-[26px] px-2 text-[11px]"
                : "h-[30px] px-2.5 text-[12px]",
              selected
                ? "rocker-keycap-active"
                : "bg-transparent text-[var(--ink-muted)] border-transparent hover:text-[var(--ink-secondary)]",
              optionClassName,
            )}
          >
            {opt.icon}
            <span>{opt.label}</span>
          </button>
        );
      })}
    </div>
  );
}
