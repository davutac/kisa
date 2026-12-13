// The same list treatment for menu commands, selects and suggestions.
// Each control keeps its own placement, dimensions and keyboard behavior.
export const popupListClassName =
  "bg-popover text-popover-foreground ring-foreground/10 max-h-(--available-height) origin-(--transform-origin) overflow-x-hidden overflow-y-auto rounded-lg p-1 shadow-md ring-1 outline-none";

export const popupItemClassName =
  "data-highlighted:bg-foreground/10 data-highlighted:text-accent-foreground relative flex min-h-7 cursor-default items-center gap-2 rounded-md px-2 py-1 text-xs/relaxed outline-hidden select-none data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-3.5";
