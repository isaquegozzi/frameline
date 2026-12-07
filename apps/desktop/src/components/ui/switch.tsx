import * as React from "react";
import * as SwitchPrimitive from "@radix-ui/react-switch";
import { cn } from "@/lib/utils";

export const Switch = React.forwardRef<
  React.ComponentRef<typeof SwitchPrimitive.Root>,
  React.ComponentPropsWithoutRef<typeof SwitchPrimitive.Root>
>(({ className, ...props }, ref) => (
  <SwitchPrimitive.Root
    ref={ref}
    className={cn(
      "peer inline-flex h-[20px] w-[36px] shrink-0 cursor-pointer items-center rounded-[var(--radius-pill)] p-[2px]",
      "border border-[rgba(255,255,255,0.10)] bg-[var(--well-inset)] shadow-[inset_0_1px_3px_rgba(0,0,0,0.75)]",
      "transition-[background-color,border-color] duration-150 ease-out focus-ring",
      "data-[state=checked]:bg-[var(--tungsten)] data-[state=checked]:border-[rgba(255,255,255,0.22)] data-[state=checked]:shadow-[inset_0_1px_2px_rgba(0,0,0,0.28)]",
      "disabled:cursor-not-allowed disabled:opacity-40",
      className,
    )}
    {...props}
  >
    <SwitchPrimitive.Thumb
      className={cn(
        "pointer-events-none block h-[14px] w-[14px] rounded-full",
        "bg-[radial-gradient(circle_at_38%_30%,#FAF8F3_0%,#D4D0C8_62%,#A19D95_100%)]",
        "shadow-[inset_0_1px_0_rgba(255,255,255,0.85),0_1px_3px_rgba(0,0,0,0.65)]",
        "data-[state=checked]:bg-[radial-gradient(circle_at_38%_30%,#FFFFFF_0%,#F4F2EC_65%,#D8D3C8_100%)]",
        "transition-transform duration-150 [transition-timing-function:var(--ease-out)]",
        "translate-x-0 data-[state=checked]:translate-x-[16px]",
      )}
    />
  </SwitchPrimitive.Root>
));

Switch.displayName = "Switch";
