import { m, useReducedMotionConfig } from "motion/react";
import type { ReactNode } from "react";

import { Item, ItemContent } from "@/components/ui/item";
import { easeInOut, NO_MOTION } from "@/lib/motion";
import { cn } from "@/lib/utils";
import {
  MailListActions,
  MailListCell,
  MailListOpen,
} from "@/primitives/mail-list";

/** The revealed width must match the grid tracks, including during a resize. */
export const MAIL_ACTION_COLUMN_WIDTH = 48;

export const mailActionClassName =
  "size-full min-w-0 rounded-none border-0 text-muted-foreground focus-visible:ring-inset active:not-aria-[haspopup]:scale-100 [&_svg:not([class*='size-'])]:size-4";

interface MailRowCellProps {
  readonly actionsWidth: number;
  readonly children: ReactNode;
  readonly className?: string;
  readonly disabled?: boolean;
  readonly isChecked?: boolean;
  readonly isHovered: boolean;
  readonly isSelected: boolean;
  readonly leadingAction?: ReactNode;
  readonly openLabel: string;
  readonly openShortcut?: string;
}

export const MailRowCell = ({
  actionsWidth,
  children,
  className,
  disabled,
  isChecked,
  isHovered,
  isSelected,
  leadingAction,
  openLabel,
  openShortcut,
}: MailRowCellProps) => {
  const reduceMotion = useReducedMotionConfig();

  const rowBackground = cn(
    isHovered && "bg-foreground/4",
    isSelected && "bg-foreground/7",
    isChecked && "bg-foreground/10"
  );

  return (
    <MailListCell
      className={cn(
        "bg-background relative z-10",
        leadingAction && "grid grid-cols-[5.5rem_minmax(0,1fr)]",
        isSelected &&
          "before:bg-foreground/65 before:pointer-events-none before:absolute before:inset-y-0 before:left-0 before:z-20 before:w-0.5"
      )}
      render={
        <m.div
          animate={{ marginRight: actionsWidth }}
          initial={false}
          transition={reduceMotion ? NO_MOTION : easeInOut(0.26)}
        />
      }
    >
      {leadingAction && (
        <div
          className={cn("grid transition-colors duration-100", rowBackground)}
        >
          {leadingAction}
        </div>
      )}
      <Item
        className={cn(
          "relative grid grid-cols-[minmax(0,1fr)] items-start rounded-none border-0 px-4 py-3",
          className,
          rowBackground
        )}
      >
        <MailListOpen
          aria-disabled={disabled}
          aria-keyshortcuts={openShortcut}
          aria-label={openLabel}
          className="absolute inset-0 z-0 text-left outline-none"
        />
        <ItemContent className="pointer-events-none relative z-10 min-w-0 gap-0.5">
          {children}
        </ItemContent>
      </Item>
    </MailListCell>
  );
};

// Keep covered buttons out of the focus order. Each button fills its cell,
// with its focus outline inset so the list edge never crops it.
export const MailRowActions = ({
  children,
  isRevealed,
  singleRow = false,
}: {
  readonly children: ReactNode;
  readonly isRevealed: boolean;
  readonly singleRow?: boolean;
}) => {
  const reduceMotion = useReducedMotionConfig();

  return (
    <MailListActions
      className={cn(
        "bg-card absolute inset-y-0 right-0 grid grid-flow-col overflow-hidden",
        singleRow ? "grid-rows-1" : "grid-rows-2"
      )}
      inert={!isRevealed}
      style={{ gridAutoColumns: MAIL_ACTION_COLUMN_WIDTH }}
      render={
        <m.div
          animate={{ opacity: isRevealed ? 1 : 0 }}
          initial={false}
          transition={
            reduceMotion ? NO_MOTION : { ...easeInOut(0.18), delay: 0.05 }
          }
        />
      }
    >
      {children}
    </MailListActions>
  );
};
