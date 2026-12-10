import { ChevronDownIcon, PipetteIcon, RotateCcwIcon } from "lucide-react";
import { useId } from "react";

import { Button } from "@/components/ui/button";
import {
  ColorPicker,
  ColorPickerArea,
  ColorPickerAreaThumb,
  ColorPickerEyeDropper,
  ColorPickerInput,
  ColorPickerSlider,
  ColorPickerSliderThumb,
  ColorPickerSwatch,
} from "@/components/ui/color-picker";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { cn } from "@/lib/utils";
import { isValidSignatureAccentColor } from "@/shared/email-signature";

import { signatureFieldLabelClassName } from "./signature-controls";

const FALLBACK_PICKER_COLOR = "#3b82f6";

interface SignatureAccentFieldProps {
  readonly disabled: boolean;
  readonly onValueChange: (color: string | undefined) => void;
  readonly value: string | undefined;
}

const SignatureAccentField = ({
  disabled,
  onValueChange,
  value,
}: SignatureAccentFieldProps) => {
  const captionId = useId();
  const pickerValue = value ?? FALLBACK_PICKER_COLOR;

  return (
    <ColorPicker
      aria-labelledby={captionId}
      className="min-w-0 flex-row items-center justify-between gap-3"
      disabled={disabled}
      format="hex"
      onValueChange={(next, details) => {
        const color = next.toLowerCase();

        if (!isValidSignatureAccentColor(color)) {
          details.cancel();

          return;
        }

        onValueChange(color);
      }}
      space="hsv"
      value={pickerValue}
    >
      <span
        className={cn("text-xs select-none", signatureFieldLabelClassName)}
        id={captionId}
      >
        Accent color
      </span>
      {/* Reset sits before the trigger, so the trigger keeps its place at the
          trailing edge whether or not a color is set. */}
      <div className="flex shrink-0 items-center gap-1.5">
        {value === undefined ? null : (
          <Button
            aria-label="Reset accent color"
            disabled={disabled}
            onClick={() => onValueChange(undefined)}
            size="icon"
            title="Use default color"
            type="button"
            variant="ghost"
          >
            <RotateCcwIcon aria-hidden="true" />
          </Button>
        )}
        <Popover>
          <PopoverTrigger
            aria-label="Pick accent color"
            disabled={disabled}
            render={
              <Button
                className="w-32 justify-start"
                type="button"
                variant="outline"
              />
            }
          >
            {value === undefined ? (
              <span
                aria-hidden="true"
                className="border-border bg-muted size-3.5 shrink-0 rounded-sm border"
              />
            ) : (
              <ColorPickerSwatch aria-hidden="true" />
            )}
            <span
              className={cn(
                "truncate text-xs",
                value !== undefined && "font-mono"
              )}
            >
              {value ?? "Default"}
            </span>
            <ChevronDownIcon className="text-muted-foreground ml-auto" />
          </PopoverTrigger>
          <PopoverContent
            align="end"
            aria-label="Pick accent color"
            className="w-64 gap-2"
          >
            <ColorPickerArea>
              <ColorPickerAreaThumb />
            </ColorPickerArea>
            <ColorPickerSlider channel="hue">
              <ColorPickerSliderThumb />
            </ColorPickerSlider>
            <div className="flex items-center gap-1.5">
              <ColorPickerInput aria-label="Accent hex color" />
              <ColorPickerEyeDropper
                aria-label="Pick accent color from screen"
                title="Pick from screen"
              >
                <PipetteIcon aria-hidden="true" />
              </ColorPickerEyeDropper>
            </div>
          </PopoverContent>
        </Popover>
      </div>
    </ColorPicker>
  );
};

export default SignatureAccentField;
