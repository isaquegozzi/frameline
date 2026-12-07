import * as React from "react";
import * as TabsPrimitive from "@radix-ui/react-tabs";
import { cn } from "@/lib/utils";

export const Tabs = TabsPrimitive.Root;

export const TabsList = React.forwardRef<
  React.ComponentRef<typeof TabsPrimitive.List>,
  React.ComponentPropsWithoutRef<typeof TabsPrimitive.List>
>(({ className, ...props }, ref) => (
  <TabsPrimitive.List
    ref={ref}
    className={cn(
      "hardware-well grid w-full grid-cols-4 gap-0.5 lg:gap-1 p-[3px] rounded-[var(--radius-md)]",
      className,
    )}
    {...props}
  />
));
TabsList.displayName = "TabsList";

export const TabsTrigger = React.forwardRef<
  React.ComponentRef<typeof TabsPrimitive.Trigger>,
  React.ComponentPropsWithoutRef<typeof TabsPrimitive.Trigger>
>(({ className, ...props }, ref) => (
  <TabsPrimitive.Trigger
    ref={ref}
    className={cn(
      "relative inline-flex min-w-0 flex-col items-center justify-center gap-1 py-1.5 px-0.5 lg:px-1 rounded-[var(--radius-sm)]",
      "text-[10px] lg:text-[11px] font-medium text-[var(--ink-muted)] cursor-pointer select-none whitespace-nowrap",
      "border border-transparent pressable focus-ring",
      "hover:text-[var(--ink-secondary)]",
      "data-[state=active]:bg-[linear-gradient(180deg,#252830_0%,#1B1D23_100%)]",
      "data-[state=active]:text-[var(--ink-primary)]",
      "data-[state=active]:border-[rgba(255,255,255,0.11)]",
      "data-[state=active]:shadow-[inset_0_1px_0_rgba(255,255,255,0.12),0_1px_3px_rgba(0,0,0,0.55)]",
      "after:content-[''] after:pointer-events-none after:absolute after:bottom-[2px] after:left-1/2 after:-translate-x-1/2",
      "after:h-[2px] after:w-5 after:rounded-full after:bg-[var(--tungsten)] after:opacity-0",
      "after:transition-opacity after:duration-150 data-[state=active]:after:opacity-100",
      className,
    )}
    {...props}
  />
));
TabsTrigger.displayName = "TabsTrigger";

export const TabsContent = React.forwardRef<
  React.ComponentRef<typeof TabsPrimitive.Content>,
  React.ComponentPropsWithoutRef<typeof TabsPrimitive.Content>
>(({ className, ...props }, ref) => (
  <TabsPrimitive.Content
    ref={ref}
    className={cn("focus-ring outline-none", className)}
    {...props}
  />
));
TabsContent.displayName = "TabsContent";
