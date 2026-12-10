import { useId } from "react";

import { Toggle, ToggleGroup } from "@/components/ui/toggle";
import { cn } from "@/lib/utils";

export const signatureSectionTitleClassName = "text-xs font-medium";

export const signatureFieldLabelClassName = "text-muted-foreground font-normal";

// A choice of a few, drawn as a track with the chosen option raised on it.
// The raised look is repeated under hover because the option's own hover fill
// has the same specificity and would otherwise flatten it.
export const segmentTrackClassName = "bg-muted w-fit gap-0.5 rounded-lg p-0.5";

export const tabSegmentClassName =
  "h-6 px-2.5 text-xs data-selected:bg-background data-selected:shadow-xs data-selected:hover:bg-background dark:data-selected:bg-foreground/15 dark:data-selected:hover:bg-foreground/15";

const toggleSegmentClassName =
  "text-muted-foreground px-2.5 data-pressed:bg-background data-pressed:text-foreground data-pressed:shadow-xs data-pressed:hover:bg-background dark:data-pressed:bg-foreground/15 dark:data-pressed:hover:bg-foreground/15";

export interface SegmentOption<Value extends string> {
  readonly ariaLabel?: string;
  readonly label: React.ReactNode;
  readonly title?: string;
  readonly value: Value;
}

interface SegmentedToggleGroupProps<Value extends string> {
  readonly "aria-label": string;
  readonly className?: string;
  readonly disabled?: boolean;
  readonly onValueChange: (value: Value) => void;
  readonly options: readonly SegmentOption<Value>[];
  readonly value: Value;
}

export const SegmentedToggleGroup = <Value extends string>({
  "aria-label": ariaLabel,
  className,
  disabled = false,
  onValueChange,
  options,
  value,
}: SegmentedToggleGroupProps<Value>) => (
  <ToggleGroup
    aria-label={ariaLabel}
    className={cn(segmentTrackClassName, className)}
    deselectable={false}
    disabled={disabled}
    onValueChange={([next]) => {
      if (next !== undefined) {
        onValueChange(next);
      }
    }}
    value={[value]}
  >
    {options.map((option) => (
      <Toggle
        aria-label={option.ariaLabel}
        className={toggleSegmentClassName}
        key={option.value}
        pressedVariant="ghost"
        size="sm"
        title={option.title}
        value={option.value}
      >
        {option.label}
      </Toggle>
    ))}
  </ToggleGroup>
);

interface SignatureSectionProps {
  readonly action?: React.ReactNode;
  readonly children: React.ReactNode;
  readonly title: string;
}

export const SignatureSection = ({
  action,
  children,
  title,
}: SignatureSectionProps) => {
  const titleId = useId();

  return (
    <section aria-labelledby={titleId} className="flex flex-col gap-2.5">
      <div className="flex min-h-6 items-center justify-between gap-3">
        <h3 className={signatureSectionTitleClassName} id={titleId}>
          {title}
        </h3>
        {action}
      </div>
      {children}
    </section>
  );
};
