import { Predicate } from "effect";
import {
  ChevronDownIcon,
  PencilIcon,
  RotateCcwIcon,
  SearchIcon,
  XIcon,
} from "lucide-react";
import { useRef, useState } from "react";

import { useConfirm } from "@/components/confirm-dialog";
import { Button } from "@/components/ui/button";
import {
  createDialogController,
  Dialog,
  DialogContent,
  DialogTrigger,
} from "@/components/ui/dialog";
import type { DialogController } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupButton,
} from "@/components/ui/input-group";
import {
  Menu,
  MenuContent,
  MenuRadioGroup,
  MenuRadioItem,
  MenuSeparator,
  MenuTrigger,
} from "@/components/ui/menu";
import {
  Settings,
  SettingsRow,
  SettingsRows,
  SettingsSection,
  SettingsSectionDescription,
  SettingsSectionHeader,
  SettingsSectionTitle,
} from "@/components/ui/settings";
import { useInstanceValue } from "@/hooks/use-instance-value";
import { isHotkeyCommandId } from "@/hotkeys/commands";
import type { HotkeyCommandId } from "@/hotkeys/commands";
import {
  filterHotkeyGroups,
  groupLabelFor,
  HOTKEY_GROUPS,
} from "@/hotkeys/groups";
import {
  saveHotkeyOverrides,
  useHotkey,
  useHotkeyOverrides,
} from "@/hotkeys/preferences";

import { toSettingsTarget } from "./settings-search";
import { useSettingsSearchTarget } from "./settings-search-target";
import ShortcutEditor from "./shortcut-editor";
import ShortcutKeys from "./shortcut-keys";

const VIEWS = [
  { id: "all", label: "All shortcuts" },
  { id: "custom", label: "Customized" },
  { id: "unassigned", label: "Unassigned" },
];

const ShortcutFilterMenu = ({
  view,
  onViewChange,
}: Pick<SettingsShortcutsPageProps, "view" | "onViewChange">) => {
  const active = [...VIEWS, ...HOTKEY_GROUPS].find((item) => item.id === view);

  return (
    <Menu>
      <MenuTrigger
        render={
          <Button
            aria-label={`Show shortcuts, ${active?.label}`}
            className="h-8 max-w-40 gap-2 font-normal"
            variant="secondary"
          />
        }
      >
        <span className="truncate">{active?.label}</span>
        <ChevronDownIcon aria-hidden="true" className="text-muted-foreground" />
      </MenuTrigger>
      <MenuContent align="end" className="w-52">
        <MenuRadioGroup onValueChange={onViewChange} value={view}>
          {VIEWS.map(({ id, label }) => (
            <MenuRadioItem closeOnSelect key={id} value={id}>
              {label}
            </MenuRadioItem>
          ))}
          <MenuSeparator />
          {HOTKEY_GROUPS.map(({ id, label, commands }) => (
            <MenuRadioItem closeOnSelect key={id} value={id}>
              {label}
              <span
                aria-hidden="true"
                className="text-muted-foreground ml-auto tabular-nums"
              >
                {commands.length}
              </span>
            </MenuRadioItem>
          ))}
        </MenuRadioGroup>
      </MenuContent>
    </Menu>
  );
};

const ShortcutRow = ({
  id,
  editor,
  custom,
}: {
  readonly id: HotkeyCommandId;
  readonly editor: DialogController<HotkeyCommandId>;
  readonly custom: boolean;
}) => {
  const target = useSettingsSearchTarget<HTMLButtonElement>(
    toSettingsTarget("shortcuts", id)
  );

  const { aria, hints, label } = useHotkey(id);

  const keys =
    aria?.replaceAll("Meta+", "Command+").replaceAll(" ", " or ") ??
    "Unassigned";

  return (
    <SettingsRow className="min-h-0 p-0 md:px-0 [&:first-child>button]:rounded-t-xl [&:last-child>button]:rounded-b-xl">
      <DialogTrigger
        {...target}
        aria-label={`Edit shortcut for ${label} in ${groupLabelFor(id)}, ${custom ? "custom, " : ""}${keys}`}
        controller={editor}
        payload={id}
        render={
          <Button
            className="data-[search-highlighted]:bg-muted h-auto min-h-11 w-full justify-start gap-2 rounded-none px-5 py-2 text-start text-sm font-normal whitespace-normal focus-visible:ring-inset"
            variant="ghost"
          />
        }
      >
        <span>{label}</span>
        {custom ? (
          <span className="text-muted-foreground text-xs">Custom</span>
        ) : null}
        <PencilIcon
          aria-hidden="true"
          className="text-muted-foreground size-3 opacity-0 group-hover/button:opacity-100 group-focus-visible/button:opacity-100"
        />
        <ShortcutKeys
          className="ms-auto max-w-[55%] justify-end"
          hints={hints}
        />
      </DialogTrigger>
    </SettingsRow>
  );
};

interface SettingsShortcutsPageProps {
  readonly filter: string;
  readonly onFilterChange: (value: string) => void;
  readonly onViewChange: (view: string) => void;
  readonly view: string;
}

const SettingsShortcutsPage = ({
  filter,
  onFilterChange,
  onViewChange,
  view,
}: SettingsShortcutsPageProps) => {
  const confirm = useConfirm();
  const overrides = useHotkeyOverrides();
  const editor = useInstanceValue(createDialogController<HotkeyCommandId>);
  const [editing, setEditing] = useState<HotkeyCommandId | null>(null);
  const [resetFailed, setResetFailed] = useState(false);
  const filterRef = useRef<HTMLInputElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const groups = filterHotkeyGroups(filter, overrides, view);

  const onlyResult =
    groups.length === 1 && groups[0]?.commands.length === 1
      ? groups[0].commands[0]?.id
      : undefined;

  const hasChanges = Object.keys(overrides).length > 0;

  const updateFilter = (value: string) => {
    scrollRef.current?.scrollTo({ top: 0 });
    onFilterChange(value);
  };

  const changeView = (value: string) => {
    scrollRef.current?.scrollTo({ top: 0 });
    onViewChange(value);
  };

  const clearFilters = () => {
    updateFilter("");
    onViewChange("all");
    filterRef.current?.focus();
  };

  const reset = async () => {
    if (
      await confirm({
        title: "Restore all default shortcuts?",
        description:
          "Your custom shortcuts will be removed and unassigned actions will get their original keys back.",
        confirmLabel: "Restore defaults",
        confirmVariant: "destructive",
      })
    ) {
      const saved = saveHotkeyOverrides({});
      setResetFailed(!saved);

      if (saved) {
        clearFilters();
      }
    }
  };

  return (
    <>
      <div className="shrink-0 px-6 md:px-10">
        <div className="mx-auto flex w-full max-w-3xl items-center gap-2 pt-5 pb-3">
          <InputGroup className="h-8">
            <InputGroupAddon>
              <SearchIcon aria-hidden="true" />
            </InputGroupAddon>
            <Input
              aria-label="Filter shortcuts"
              className="md:text-[13px]"
              data-shortcut-filter=""
              onKeyDown={(event) => {
                if (
                  event.nativeEvent.isComposing ||
                  event.nativeEvent.keyCode === 229
                ) {
                  return;
                }

                if (event.key === "Escape" && filter) {
                  event.preventDefault();
                  updateFilter("");
                } else if (
                  event.key === "Enter" &&
                  onlyResult &&
                  !event.repeat
                ) {
                  event.preventDefault();
                  void editor.open({ payload: onlyResult });
                }
              }}
              onValueChange={updateFilter}
              placeholder="Search actions or keys"
              ref={filterRef}
              value={filter}
            />
            {filter ? (
              <InputGroupAddon align="inline-end">
                <InputGroupButton
                  aria-label="Clear shortcut filter"
                  onClick={() => {
                    updateFilter("");
                    filterRef.current?.focus();
                  }}
                  size="icon-xs"
                >
                  <XIcon aria-hidden="true" />
                </InputGroupButton>
              </InputGroupAddon>
            ) : null}
          </InputGroup>
          <ShortcutFilterMenu onViewChange={changeView} view={view} />
          {hasChanges ? (
            <Button onClick={reset} variant="ghost">
              <RotateCcwIcon aria-hidden="true" />
              Reset all
            </Button>
          ) : null}
        </div>
      </div>
      <div
        className="scroll-fade-y min-h-0 flex-1 overflow-y-auto px-6 pt-2 pb-12 [--scroll-fade-t-size:0.5rem] md:px-10"
        ref={scrollRef}
      >
        <Settings className="gap-6">
          {resetFailed ? (
            <p className="text-destructive text-xs" role="alert">
              Couldn’t reset shortcuts. Try again.
            </p>
          ) : null}
          {groups.length === 0 ? (
            <div className="flex flex-col items-center gap-3 py-8">
              <output className="text-muted-foreground text-center text-sm">
                {view === "custom" && !hasChanges
                  ? "You’re using the default shortcuts."
                  : "No shortcuts match your filters."}
              </output>
              <Button variant="secondary" onClick={clearFilters}>
                Show all shortcuts
              </Button>
            </div>
          ) : null}
          {groups.map((group) => (
            <SettingsSection
              aria-labelledby={`shortcuts-${group.id}`}
              key={group.id}
            >
              <SettingsSectionHeader>
                <SettingsSectionTitle id={`shortcuts-${group.id}`}>
                  {group.label}
                </SettingsSectionTitle>
                {group.id === "accounts" ? (
                  <SettingsSectionDescription className="pl-5 text-xs">
                    Numbers follow the sidebar order. Sender shortcuts apply to
                    new emails.
                  </SettingsSectionDescription>
                ) : null}
              </SettingsSectionHeader>
              <SettingsRows>
                {group.commands.map(({ id }) => (
                  <ShortcutRow
                    id={id}
                    key={id}
                    editor={editor}
                    custom={overrides[id] !== undefined}
                  />
                ))}
              </SettingsRows>
            </SettingsSection>
          ))}
        </Settings>
      </div>
      <Dialog
        controller={editor}
        onPayloadChange={(payload) => {
          if (Predicate.isString(payload) && isHotkeyCommandId(payload)) {
            setEditing(payload);
          }
        }}
      >
        <DialogContent
          className="max-h-[calc(100svh-2rem)] grid-rows-[auto_minmax(0,1fr)_auto] gap-5 p-5 sm:max-w-md"
          initialFocus="input"
          showCloseButton={false}
        >
          {editing === null ? null : (
            <ShortcutEditor
              command={editing}
              key={editing}
              onSaved={() => {
                editor.close();
                setResetFailed(false);
              }}
            />
          )}
        </DialogContent>
      </Dialog>
    </>
  );
};

export default SettingsShortcutsPage;
