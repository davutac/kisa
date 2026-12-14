import { Kbd } from "@/components/ui/kbd";
import { cn } from "@/lib/utils";

/** Separate alternatives from the modifiers that are pressed together. */
const ShortcutKeys = ({
  hints,
  className,
}: {
  readonly hints: readonly string[];
  readonly className?: string;
}) => (
  <span
    className={cn(
      "inline-flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1",
      className
    )}
  >
    {hints.length === 0 ? (
      <span className="text-muted-foreground text-xs">Unassigned</span>
    ) : null}
    {hints.map((hint, index) => (
      <span className="inline-flex items-center gap-1.5" key={hint}>
        {index > 0 ? (
          <span className="text-muted-foreground text-xs font-normal">or</span>
        ) : null}
        <Kbd className="text-foreground h-5.5 min-w-6 rounded-md border px-1.5 text-xs">
          {hint}
        </Kbd>
      </span>
    ))}
  </span>
);

export default ShortcutKeys;
