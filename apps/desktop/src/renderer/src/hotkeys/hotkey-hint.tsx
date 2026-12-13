import { Kbd, KbdGroup } from "@/components/ui/kbd";
import type { HotkeyCommandId } from "@/hotkeys/commands";
import { useHotkey } from "@/hotkeys/preferences";
import { cn } from "@/lib/utils";

interface HotkeyHintProps {
  readonly alternate?: HotkeyCommandId;
  readonly className?: string;
  readonly command: HotkeyCommandId;
}

export const HotkeyHint = ({
  alternate,
  className,
  command,
}: HotkeyHintProps) => {
  const { hints } = useHotkey(command, alternate);

  if (hints.length === 0) {
    return null;
  }

  return (
    <KbdGroup
      aria-hidden="true"
      className={cn(
        "in-data-[slot=tooltip-content]:max-w-52 in-data-[slot=tooltip-content]:flex-wrap in-data-[slot=tooltip-content]:justify-end in-data-[slot=tooltip-content]:gap-y-1",
        className
      )}
    >
      {hints.map((binding, index) => (
        <span
          className="hidden shrink-0 items-center gap-1 whitespace-nowrap first:inline-flex in-data-[slot=tooltip-content]:inline-flex"
          key={`${command}:${binding}`}
        >
          {index > 0 ? <span className="ms-0.5 opacity-75">or</span> : null}
          <Kbd>{binding}</Kbd>
        </span>
      ))}
    </KbdGroup>
  );
};
