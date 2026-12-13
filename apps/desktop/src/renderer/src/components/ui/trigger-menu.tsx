import {
  TriggerMenuContent as TriggerMenuContentPrimitive,
  TriggerMenuEmpty as TriggerMenuEmptyPrimitive,
  TriggerMenuItem as TriggerMenuItemPrimitive,
  TriggerMenuStatus as TriggerMenuStatusPrimitive,
} from "@ui-sdk/react/trigger-menu";

import {
  popupItemClassName,
  popupListClassName,
} from "@/components/ui/popup-styles";
import { cn } from "@/lib/utils";

export {
  createTriggerMenuController,
  TriggerMenu,
  TriggerMenuList,
} from "@ui-sdk/react/trigger-menu";

type ClassNameProps<Props> = Omit<Props, "className"> & { className?: string };

const TriggerMenuContent = ({
  className,
  sideOffset = 4,
  ...props
}: ClassNameProps<
  React.ComponentProps<typeof TriggerMenuContentPrimitive>
>) => (
  <TriggerMenuContentPrimitive
    sideOffset={sideOffset}
    className={cn(
      popupListClassName,
      "max-h-40 min-w-56 overscroll-contain transition-[opacity,scale] duration-100 data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0",
      className
    )}
    {...props}
  />
);

const TriggerMenuItem = <T = string,>({
  className,
  ...props
}: ClassNameProps<
  React.ComponentProps<typeof TriggerMenuItemPrimitive<T>>
>) => (
  <TriggerMenuItemPrimitive
    className={cn(
      popupItemClassName,
      "w-full flex-col items-start gap-0 py-1.5 text-left",
      className
    )}
    {...props}
  />
);

const TriggerMenuEmpty = ({
  className,
  ...props
}: ClassNameProps<React.ComponentProps<typeof TriggerMenuEmptyPrimitive>>) => (
  <TriggerMenuEmptyPrimitive
    className={cn(
      "text-muted-foreground px-2 py-1.5 text-xs empty:hidden",
      className
    )}
    {...props}
  />
);

// The count and keys are for screen readers; the open list already shows them.
const TriggerMenuStatus = ({
  className,
  ...props
}: ClassNameProps<React.ComponentProps<typeof TriggerMenuStatusPrimitive>>) => (
  <TriggerMenuStatusPrimitive className={cn("sr-only", className)} {...props} />
);

export {
  TriggerMenuContent,
  TriggerMenuEmpty,
  TriggerMenuItem,
  TriggerMenuStatus,
};
