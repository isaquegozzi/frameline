import * as React from "react";
import { cn } from "@/lib/utils";

export type ButtonVariant =
  | "secondary"
  | "default"
  | "primary"
  | "record"
  | "crimson"
  | "accent"
  | "ghost"
  | "subtle";

export type ButtonSize = "sm" | "md" | "icon";

export interface ButtonProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  active?: boolean;
}

const VARIANT_CLASSES: Record<ButtonVariant, string> = {
  secondary: "btn-keycap",
  default: "btn-keycap",
  primary: "btn-primary-ivory",
  record: "btn-record-shutter",
  crimson: "btn-record-shutter",
  accent: "btn-tungsten",
  ghost: "btn-ghost-clean",
  subtle: "btn-subtle-well",
};

const SIZE_CLASSES: Record<ButtonSize, string> = {
  sm: "h-7 min-h-[28px] min-w-[28px] px-2.5 text-[12px] rounded-[var(--radius-sm)] gap-1.5",
  md: "h-8 min-h-[32px] min-w-[32px] px-3 text-[12px] rounded-[var(--radius-sm)] gap-1.5",
  icon: "h-7 w-7 min-h-[28px] min-w-[28px] p-0 rounded-[var(--radius-sm)] justify-center",
};

export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  (
    {
      className,
      variant = "secondary",
      size = "md",
      active = false,
      type = "button",
      ...props
    },
    ref,
  ) => {
    const isSolidCta =
      variant === "primary" ||
      variant === "record" ||
      variant === "crimson" ||
      variant === "accent";

    return (
      <button
        ref={ref}
        type={type}
        data-active={active ? "true" : undefined}
        className={cn(
          "inline-flex items-center justify-center whitespace-nowrap font-medium select-none cursor-pointer",
          "pressable focus-ring disabled:opacity-40 disabled:pointer-events-none",
          VARIANT_CLASSES[variant],
          SIZE_CLASSES[size],
          active && !isSolidCta && "border-[var(--tungsten-border)] text-[var(--ink-primary)]",
          className,
        )}
        {...props}
      />
    );
  },
);

Button.displayName = "Button";
