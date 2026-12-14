import { PlusIcon, TriangleAlertIcon, XIcon } from "lucide-react";
import { useId, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { flushSync } from "react-dom";

import { Button } from "@/components/ui/button";
import {
  DialogClose,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Kbd } from "@/components/ui/kbd";
import {
  defaultBindings,
  formatBinding,
  recordBinding,
  worksInText,
} from "@/hotkeys/bindings";
import { HOTKEY_COMMANDS } from "@/hotkeys/commands";
import type { HotkeyCommandId } from "@/hotkeys/commands";
import { groupLabelFor } from "@/hotkeys/groups";
import {
  bindingsFor,
  bindingsProblem,
  changeHotkeys,
  findHotkeyConflicts,
  MAX_BINDINGS,
  sameBindings,
} from "@/hotkeys/keymap";
import { saveHotkeyOverrides, useHotkeyOverrides } from "@/hotkeys/preferences";
import { MAX_BULK_THREADS } from "@/shared/ipc/mail";

import ShortcutKeys from "./shortcut-keys";

const GRID_ARROWS = "Arrow keys still navigate a focused mail list.";
const GRID_ENTER = "Enter still activates a focused button in the mail list.";

const TRASH_NOTE =
  "In Spam or Trash, this asks for confirmation before deleting permanently.";

const CLEANUP_NOTE =
  "Sends the subject and draft text to your configured AI provider for editing.";

const COMMAND_NOTES: Partial<Record<HotkeyCommandId, string>> = {
  "composer.clean": CLEANUP_NOTE,
  "composer.discard":
    "Also discards a highlighted stash or the scheduled email being edited.",
  "composer.stash":
    "Opens Stash on a blank draft and saves edits to scheduled mail.",
  "composer.send": "Uses Send now, even when a delivery time is selected.",
  "composer.schedule": "Opens the schedule menu or confirms the selected time.",
  "composer.clearSchedule":
    "Removes the selected send time from a new draft. It doesn’t cancel scheduled mail.",
  "composer.openStash": "Opens the picker when you have stashed drafts.",
  "mailbox.selectAll": `Selects up to ${MAX_BULK_THREADS.toLocaleString()} loaded conversations. New arrivals stay unselected.`,
  "mailbox.nextThread": GRID_ARROWS,
  "mailbox.openThread": GRID_ENTER,
  "mailbox.previousThread": GRID_ARROWS,
  "mailbox.reload":
    "Reloads the local list or retries a failed page. Mail sync runs separately.",
  "mailbox.trashThread": TRASH_NOTE,
  "scheduled.next": GRID_ARROWS,
  "scheduled.open": GRID_ENTER,
  "scheduled.previous": GRID_ARROWS,
  "thread.categorize":
    "Uses your configured AI provider to suggest and apply labels.",
  "thread.copyMessage": "Copies the selected message when it’s expanded.",
  "thread.toggleMessageColors":
    "Switches the selected message between its original colors and dark mode when available.",
  "thread.nextConversation": "Moves through the list in the main window.",
  "thread.previousConversation": "Moves through the list in the main window.",
  "thread.replyAllToMessage":
    "Available when the selected message has at least two people to reply to. Bcc recipients are excluded.",
  "thread.discardDraft": "Asks before deleting the saved reply or forward.",
  "thread.trashThread": TRASH_NOTE,
  "threadComposer.clean": CLEANUP_NOTE,
  "threadComposer.createReply":
    "Opens the AI writing prompt in an empty reply.",
  "threadComposer.discard": "Asks before deleting the reply or forward.",
};

const toFields = (bindings: readonly string[]) =>
  (bindings.length === 0 ? [""] : bindings).map((value) => ({
    id: value,
    value,
  }));

const textFieldNote = (
  command: HotkeyCommandId,
  bindings: readonly string[]
) => {
  const allowed = bindings.filter((binding) => worksInText(command, binding));

  if (allowed.length === bindings.length) {
    return;
  }

  return allowed.length === 0
    ? "Use this shortcut outside text fields."
    : `In text fields, use ${allowed.map((binding) => formatBinding(binding)).join(" or ")}.`;
};

const ShortcutEditor = ({
  command,
  onSaved,
}: {
  readonly command: HotkeyCommandId;
  readonly onSaved: () => void;
}) => {
  const overrides = useHotkeyOverrides();
  const current = bindingsFor(overrides, command);
  const { label } = HOTKEY_COMMANDS[command];
  const defaults = defaultBindings(command);
  const [fields, setFields] = useState(() => toFields(current));

  const [error, setError] = useState<{
    binding: string;
    id: string;
    message: string;
  }>();

  const [saveFailed, setSaveFailed] = useState(false);
  const messageId = useId();
  const list = useRef<HTMLDivElement>(null);
  const counter = useRef(0);
  const bindings = fields.map(({ value }) => value).filter(Boolean);

  const conflicts = error
    ? []
    : findHotkeyConflicts(overrides, command, bindings);

  const note =
    COMMAND_NOTES[command] ??
    (error || conflicts.length > 0
      ? undefined
      : textFieldNote(command, bindings));

  const changed = !sameBindings(bindings, current);
  const hasBlank = fields.length !== bindings.length;
  const canSave = changed && !error && !(hasBlank && bindings.length > 0);

  const canReset =
    !sameBindings(defaults, bindings) ||
    error !== undefined ||
    fields.length !== Math.max(1, bindings.length);

  const replaceFields = (next: typeof fields, focus: number) => {
    flushSync(() => {
      setError(undefined);
      setSaveFailed(false);
      setFields(next.length === 0 ? toFields([]) : next);
    });
    list.current?.querySelectorAll("input")[focus]?.focus();
  };

  const save = () => {
    if (!canSave) {
      return;
    }

    if (!saveHotkeyOverrides(changeHotkeys(overrides, command, bindings))) {
      setSaveFailed(true);

      return;
    }

    onSaved();
  };

  const record = (event: KeyboardEvent<HTMLInputElement>, fieldId: string) => {
    if (event.key === "Escape" || event.key === "Tab") {
      return;
    }

    event.preventDefault();
    const binding = recordBinding(event.nativeEvent);

    if (binding === undefined) {
      return;
    }

    const next = fields.map((field) =>
      field.id === fieldId ? { ...field, value: binding } : field
    );

    const problem = bindingsProblem(
      command,
      next
        .filter((field) => field.value || field.id === fieldId)
        .map(({ value }) => value)
    );

    setSaveFailed(false);
    setError(problem ? { binding, id: fieldId, message: problem } : undefined);

    if (!problem) {
      setFields(next);
    }
  };

  return (
    <>
      <DialogHeader>
        <span className="text-muted-foreground text-xs">
          {groupLabelFor(command)}
        </span>
        <DialogTitle className="text-base">{label}</DialogTitle>
        <DialogDescription>
          Press a new shortcut in a field. Press Escape to cancel.
        </DialogDescription>
      </DialogHeader>
      <div
        className="-mx-1 -my-1 grid min-h-0 gap-2 overflow-y-auto p-1"
        ref={list}
      >
        {fields.map(({ id, value }, index) => (
          <div className="flex items-center gap-2" key={id}>
            <Input
              aria-describedby={messageId}
              aria-invalid={error?.id === id || undefined}
              aria-label={`Shortcut ${index + 1} for ${label}`}
              className="focus:ring-ring h-10 cursor-pointer text-center font-medium caret-transparent selection:bg-transparent focus:ring-2 md:text-sm"
              onKeyDown={(event) => record(event, id)}
              placeholder={
                bindings.length === 0 ? "Unassigned" : "Press shortcut"
              }
              readOnly
              value={value ? formatBinding(value) : ""}
            />
            {fields.length === 1 && !value ? null : (
              <Button
                aria-label={
                  value
                    ? `Unassign ${formatBinding(value)}`
                    : "Remove empty shortcut"
                }
                onClick={() =>
                  replaceFields(
                    fields.filter((field) => field.id !== id),
                    Math.max(0, index - 1)
                  )
                }
                size={fields.length === 1 ? "default" : "icon"}
                title={value ? "Unassign shortcut" : "Remove empty shortcut"}
                variant="ghost"
              >
                {fields.length === 1 ? (
                  "Unassign"
                ) : (
                  <XIcon aria-hidden="true" />
                )}
              </Button>
            )}
          </div>
        ))}
        <div className="flex items-center justify-between gap-2">
          <Button
            disabled={fields.length === MAX_BINDINGS || hasBlank}
            onClick={() => {
              counter.current += 1;
              replaceFields(
                [...fields, { id: `added-${counter.current}`, value: "" }],
                fields.length
              );
            }}
            variant="ghost"
          >
            <PlusIcon aria-hidden="true" />
            Add shortcut
          </Button>
          {canReset ? (
            <Button
              onClick={() => replaceFields(toFields(defaults), 0)}
              variant="ghost"
            >
              Reset to default
            </Button>
          ) : null}
        </div>
        <div className="text-muted-foreground flex flex-wrap items-center gap-2 border-t pt-3">
          Default
          <ShortcutKeys
            hints={defaults.map((binding) => formatBinding(binding))}
          />
        </div>
        <div
          className="text-muted-foreground grid gap-2 empty:hidden"
          id={messageId}
          aria-live="polite"
        >
          {error ? (
            <p className="text-destructive flex items-center gap-1.5">
              {error.binding ? (
                <Kbd className="shrink-0 rounded-md px-1.5 text-xs text-current">
                  {formatBinding(error.binding)}
                </Kbd>
              ) : null}
              {error.message}
            </p>
          ) : null}
          {saveFailed ? (
            <p className="text-destructive">
              Couldn’t save shortcuts on this device. Try again.
            </p>
          ) : null}
          {conflicts.length > 0 ? (
            <div className="bg-muted/50 text-foreground grid gap-2 rounded-lg border p-3">
              <p className="flex items-center gap-2 font-medium">
                <TriangleAlertIcon aria-hidden="true" className="size-3.5" />
                {conflicts.length === 1
                  ? "Reassigning will remove this shortcut"
                  : "Reassigning will remove these shortcuts"}
              </p>
              <ul className="grid gap-1.5">
                {conflicts.map(({ binding, id }) => (
                  <li className="flex items-center gap-2" key={id + binding}>
                    <ShortcutKeys hints={[formatBinding(binding)]} />
                    <span>{HOTKEY_COMMANDS[id].label}</span>
                    <span className="text-muted-foreground ms-auto text-end">
                      {groupLabelFor(id)}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          ) : null}
          {note ? <p>{note}</p> : null}
        </div>
      </div>
      <DialogFooter>
        <DialogClose render={<Button variant="secondary" />}>
          Cancel
        </DialogClose>
        <Button disabled={!canSave} onClick={save}>
          {conflicts.length > 0 ? "Reassign" : "Save"}
        </Button>
      </DialogFooter>
    </>
  );
};

export default ShortcutEditor;
