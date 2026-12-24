import type { LucideIcon } from "lucide-react";
import type { ComponentProps, Dispatch } from "react";

import { inWords } from "@/lib/key-names";
import { cn } from "@/lib/utils";

import { accounts, labels } from "./mail";
import type { Action } from "./state";

export type Send = Dispatch<Action>;

const ring = "outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring";

export const Plain = ({ className, ...props }: ComponentProps<"button">) => (
  <button className={cn("cursor-default", ring, className)} type="button" {...props} />
);

/** `shortcut` is the key that works in the demo, not all that the app has. */
export const IconButton = ({
  className,
  icon: Icon,
  iconClassName = "size-4 stroke-[1.8]",
  label,
  shortcut,
  ...props
}: ComponentProps<"button"> & {
  icon: LucideIcon;
  iconClassName?: string;
  label: string;
  shortcut?: string;
}) => (
  <Plain
    aria-label={label}
    className={cn(
      "grid size-8 shrink-0 place-items-center rounded-md text-muted-foreground transition-colors enabled:hover:bg-foreground/7 enabled:hover:text-foreground disabled:opacity-50",
      className
    )}
    title={shortcut ? `${label} (${shortcut})` : label}
    {...props}
  >
    <Icon aria-hidden="true" className={iconClassName} />
  </Plain>
);

export const removal =
  "enabled:hover:bg-red-600/10 enabled:hover:text-red-600 dark:enabled:hover:bg-red-400/15 dark:enabled:hover:text-red-400";

export const ProviderIcon = ({ account, className }: { account: string; className?: string }) => {
  const provider = accounts.find(({ email }) => email === account)?.provider;
  return (
    <img
      alt=""
      className={cn(
        "size-4 shrink-0 object-contain",
        provider === "apple" && "dark:invert",
        className
      )}
      height="16"
      src={`/providers/${provider}.svg`}
      width="16"
    />
  );
};

const colors = new Map(labels.map((label) => [label.name, label]));

export const Label = ({ name }: { name: string }) => {
  const color = colors.get(name);
  return (
    <span
      className="inline-flex h-5 max-w-28 shrink-0 items-center rounded-full bg-muted px-2 text-xs font-medium text-muted-foreground"
      style={color && { backgroundColor: color.background, color: color.text }}
    >
      <span className="min-w-0 truncate">{name}</span>
    </span>
  );
};

/** One key on a button, in the visitor's own name for it: see components/key-text.astro. */
export const Key = ({ children, isStrong }: { children: string; isStrong?: boolean }) => {
  const words = inWords(children);
  return (
    <kbd
      aria-hidden="true"
      className={cn(
        "inline-flex h-5 min-w-5 items-center justify-center rounded-lg px-1 font-sans text-[0.625rem] font-medium",
        isStrong
          ? "bg-primary-foreground/15 text-primary-foreground/70"
          : "bg-foreground/8 text-muted-foreground"
      )}
    >
      {words === children ? (
        children
      ) : (
        <>
          <span className="key-symbols">{children}</span>
          <span className="key-words">{words}</span>
        </>
      )}
    </kbd>
  );
};
