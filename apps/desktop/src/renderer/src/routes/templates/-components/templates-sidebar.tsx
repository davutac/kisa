import { LoaderCircleIcon, SearchIcon } from "lucide-react";
import { useEffect, useRef } from "react";
import type { RefObject } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { InputGroup, InputGroupAddon } from "@/components/ui/input-group";
import { Kbd } from "@/components/ui/kbd";
import { useHotkey, HotkeyHint } from "@/hotkeys";
import { cn } from "@/lib/utils";
import type { ComposerTemplate } from "@/shared/ipc/templates";

import { getTemplateSummary } from "./template-draft";

interface TemplatesSidebarProps {
  readonly isLoading: boolean;
  readonly onQueryChange: (query: string) => void;
  readonly onSelect: (template: ComposerTemplate) => void;
  readonly query: string;
  readonly searchInputRef: RefObject<HTMLInputElement | null>;
  readonly selectedTemplateId?: string;
  readonly templates: readonly ComposerTemplate[];
}

/**
 * The template list beside the editor, set on the page like the app's
 * sidebar rows, with no card or divider around it. The page leaves it out
 * until the first template exists.
 */
const TemplatesSidebar = ({
  isLoading,
  onQueryChange,
  onSelect,
  query,
  searchInputRef,
  selectedTemplateId,
  templates,
}: TemplatesSidebarProps) => {
  const searchDisplay = useHotkey("templates.focusSearch");
  const next = useHotkey("templates.next");
  const previous = useHotkey("templates.previous");
  const selectedTemplateRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    selectedTemplateRef.current?.scrollIntoView({ block: "nearest" });
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- The selected row is scrolled into view whenever the selection or the list changes.
  }, [selectedTemplateId, templates]);

  let content;

  if (isLoading) {
    content = (
      <p className="text-muted-foreground flex items-center gap-2 px-2 py-2 text-[13px]">
        <LoaderCircleIcon className="size-3.5 animate-spin motion-reduce:animate-none" />
        Loading templates…
      </p>
    );
  } else if (templates.length === 0) {
    content = (
      <p className="text-muted-foreground px-2 py-2 text-[13px]">
        No matching templates.
      </p>
    );
  } else {
    const rows = templates.map((template) => {
      const isSelected = selectedTemplateId === template.id;
      const summaryId = `template-${template.id}-summary`;

      return (
        <li className="shrink-0" key={template.id}>
          <Button
            aria-current={isSelected ? "true" : undefined}
            aria-describedby={summaryId}
            aria-label={template.name}
            className={cn(
              "text-sidebar-foreground hover:bg-sidebar-accent/65 hover:text-sidebar-accent-foreground dark:hover:bg-sidebar-accent/65 flex h-auto w-full flex-col items-start justify-start gap-0.5 px-2 py-2 text-left focus-visible:ring-inset active:not-aria-[haspopup]:scale-100",
              isSelected &&
                "bg-sidebar-accent text-sidebar-accent-foreground hover:bg-sidebar-accent dark:hover:bg-sidebar-accent"
            )}
            onClick={() => onSelect(template)}
            ref={isSelected ? selectedTemplateRef : undefined}
            type="button"
            variant="ghost"
          >
            <span
              className={cn(
                "w-full truncate text-[13px]",
                isSelected ? "font-medium" : "font-normal"
              )}
            >
              {template.name}
            </span>{" "}
            <span
              className="text-muted-foreground w-full truncate text-xs"
              id={summaryId}
            >
              {getTemplateSummary(template)}
            </span>
          </Button>
        </li>
      );
    });

    content = (
      <ul
        aria-keyshortcuts={
          [next.aria, previous.aria].filter(Boolean).join(" ") || undefined
        }
        aria-label="Template list"
        className="flex flex-col gap-0.5"
      >
        {rows}
      </ul>
    );
  }

  return (
    <aside className="@container/templates flex w-[clamp(10.5rem,31%,16rem)] shrink-0 flex-col">
      <div className="shrink-0 pt-1 pr-0.5 pb-1 pl-4">
        <InputGroup className="h-8 shadow-none">
          <InputGroupAddon>
            <SearchIcon className="stroke-[1.65]" />
          </InputGroupAddon>
          <Input
            aria-keyshortcuts={searchDisplay.aria}
            aria-label={searchDisplay.label}
            className="text-[13px] md:text-[13px]"
            onChange={(event) => onQueryChange(event.currentTarget.value)}
            placeholder="Search templates"
            ref={searchInputRef}
            type="search"
            value={query}
          />
          {query === "" && searchDisplay.aria !== undefined ? (
            <InputGroupAddon
              align="inline-end"
              className="@max-[13rem]/templates:hidden"
            >
              <HotkeyHint command="templates.focusSearch" />
            </InputGroupAddon>
          ) : null}
        </InputGroup>
      </div>
      <div className="scroll-fade-y flex min-h-0 flex-1 scroll-py-5 flex-col gap-0.5 overflow-y-auto pt-1 pr-0.5 pb-2 pl-4 [--scroll-fade-size:0.75rem]">
        {content}
      </div>
      <p className="text-muted-foreground flex shrink-0 items-center gap-1.5 pt-2 pb-4 pl-4 text-xs">
        Type <Kbd>/</Kbd> in a new email
      </p>
    </aside>
  );
};

export default TemplatesSidebar;
