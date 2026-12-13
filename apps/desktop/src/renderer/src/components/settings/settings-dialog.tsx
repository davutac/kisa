import {
  DatabaseIcon,
  KeyboardIcon,
  PlusIcon,
  Settings2Icon,
  SparklesIcon,
  XIcon,
} from "lucide-react";
import { useCallback, useMemo, useRef, useState } from "react";

import AccountProviderIcon from "@/components/accounts/account-provider-icon";
import { openAccountSetup } from "@/components/accounts/open-account-setup";
import { Button } from "@/components/ui/button";
import {
  Command,
  CommandEmpty,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSearch,
  createCommandController,
} from "@/components/ui/command";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogTitle,
} from "@/components/ui/dialog";
import type { DialogController } from "@/components/ui/dialog";
import { Kbd } from "@/components/ui/kbd";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@/components/ui/tabs";
import { useInstanceValue } from "@/hooks/use-instance-value";
import { useAppCommand, useHotkey, useHotkeyLayer } from "@/hotkeys";
import { cn } from "@/lib/utils";
import { getRuntimeCapabilities } from "@/platform/desktop";
import { useAccounts } from "@/state/accounts";

import SettingsAccountPage from "./settings-account-page";
import SettingsAiPage from "./settings-ai-page";
import SettingsDataPage from "./settings-data-page";
import SettingsGeneralPage from "./settings-general-page";
import {
  APP_SETTINGS_PAGE_LABELS as PAGE_LABELS,
  getSettingsPageLabel,
  isSettingsPage,
  listSettingsPages,
  resolveSettingsPage,
  toAccountSettingsPage,
} from "./settings-pages";
import type { SettingsPage } from "./settings-pages";
import { buildSettingsSearchIndex, searchSettings } from "./settings-search";
import { SettingsSearchTargetContext } from "./settings-search-target";
import SettingsShortcutsPage from "./settings-shortcuts-page";

// Each panel scrolls itself, so a new page starts at its top. Positioned,
// so the hidden native inputs of its switches scroll with it.
const panelClassName =
  "scroll-fade-y relative min-h-0 flex-1 overflow-y-auto px-6 pt-8 pb-12 md:px-10";

interface SettingsDialogBodyProps {
  readonly navRef: React.RefObject<HTMLDivElement | null>;
  readonly onSelectPage: (page: SettingsPage) => void;
  readonly selectedPage: SettingsPage;
}

/**
 * What the open dialog shows. It mounts with each opening, so a search starts
 * empty every time, while the page is kept by the dialog around it.
 */
const SettingsDialogBody = ({
  navRef,
  onSelectPage,
  selectedPage,
}: SettingsDialogBodyProps) => {
  const {
    accounts: accountsApi,
    ai,
    appSettings,
    loginItemSettings,
    mail,
    settings,
    updates,
    window: windowApi,
  } = getRuntimeCapabilities();

  const accounts = useAccounts();
  const settingsAccounts = accountsApi === undefined ? [] : accounts;

  const pages = listSettingsPages({
    accountIds: settingsAccounts.map(({ email }) => email),
    hasAi: ai !== undefined,
    hasData: settings !== undefined,
  });

  const page = resolveSettingsPage(selectedPage, pages);
  const bodyRef = useRef<HTMLDivElement>(null);
  const search = useInstanceValue(createCommandController);
  const searchHotkey = useHotkey("settings.focusSearch");
  const [shortcutFilter, setShortcutFilter] = useState("");
  const [shortcutView, setShortcutView] = useState("all");
  const [query, setQuery] = useState("");
  const [target, setTarget] = useState<string | null>(null);
  const [highlighted, setHighlighted] = useState<string | null>(null);
  const isSearching = query.trim().length > 0;

  const results = searchSettings(
    buildSettingsSearchIndex({
      accounts: settingsAccounts,
      hasAi: ai !== undefined,
      hasAppSettings: appSettings !== undefined,
      hasLoginItem: loginItemSettings !== undefined,
      hasMail: mail !== undefined,
      hasSettings: settings !== undefined,
      hasUpdates: updates !== undefined,
      hasWindow: windowApi !== undefined,
    }),
    query
  );

  useHotkeyLayer("settings", true);
  useAppCommand("settings.focusSearch", () => search.focus(), {
    layer: bodyRef,
  });

  const onReach = useCallback((reached: string): void => {
    setTarget(null);
    setHighlighted(reached);
  }, []);

  const onLeave = useCallback((left: string): void => {
    setHighlighted((current) => (current === left ? null : current));
  }, []);

  const searchTarget = useMemo(
    () => ({ highlighted, onLeave, onReach, target }),
    [highlighted, onLeave, onReach, target]
  );

  const showResult = (id: string): void => {
    const result = results.find((item) => item.id === id);

    if (result === undefined) {
      return;
    }

    onSelectPage(result.page);
    setShortcutFilter("");
    setShortcutView("all");
    setQuery("");
    setHighlighted(null);
    setTarget(result.target);
  };

  return (
    <SettingsSearchTargetContext.Provider value={searchTarget}>
      <Tabs
        className="min-h-0 min-w-0 flex-1 gap-0"
        onValueChange={(value) => {
          if (isSettingsPage(value, pages)) {
            onSelectPage(value);
          }
        }}
        orientation="vertical"
        ref={bodyRef}
        value={page}
      >
        <div
          className="bg-sidebar flex w-56 shrink-0 flex-col gap-2 border-r p-2 pt-3"
          ref={navRef}
        >
          <Command
            autoHighlight
            className={cn(
              "h-auto shrink-0 gap-1 rounded-none bg-transparent p-0",
              isSearching && "min-h-0 flex-1"
            )}
            controller={search}
            filter={false}
            onAction={showResult}
            onQueryChange={setQuery}
            query={query}
          >
            <CommandSearch className="mx-0 mt-0">
              <CommandInput
                aria-keyshortcuts={searchHotkey.aria}
                aria-label="Search settings"
                className="text-[13px]"
                placeholder="Search"
              />
              {isSearching || searchHotkey.hints.length === 0 ? null : (
                <Kbd aria-hidden="true" className="shrink-0">
                  {searchHotkey.hints[0]}
                </Kbd>
              )}
            </CommandSearch>
            {isSearching ? (
              <CommandEmpty className="text-muted-foreground px-2 text-[13px]">
                No settings match
              </CommandEmpty>
            ) : null}
            <CommandList
              className="max-h-none min-h-0 flex-1"
              hidden={!isSearching}
            >
              {results.map((result) => (
                <CommandItem
                  className={cn(
                    "min-h-8 text-[13px]",
                    result.shortcutGroup && "flex-col items-stretch gap-0.5"
                  )}
                  key={result.id}
                  value={result.id}
                >
                  <span className="min-w-0 truncate">{result.title}</span>
                  {result.target === null ? null : (
                    <>
                      {" "}
                      <span
                        className={cn(
                          "text-muted-foreground min-w-0 shrink truncate text-xs",
                          !result.shortcutGroup && "ml-auto"
                        )}
                      >
                        {getSettingsPageLabel(result.page)}
                        {result.shortcutGroup && ` · ${result.shortcutGroup}`}
                      </span>
                    </>
                  )}
                </CommandItem>
              ))}
            </CommandList>
          </Command>

          <div
            className={cn(
              "flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto",
              isSearching && "hidden"
            )}
          >
            <TabsList aria-label="Sections">
              <TabsTab value="general">
                <Settings2Icon aria-hidden="true" />
                {PAGE_LABELS.general}
              </TabsTab>
              <TabsTab value="shortcuts">
                <KeyboardIcon aria-hidden="true" />
                {PAGE_LABELS.shortcuts}
              </TabsTab>
              {ai === undefined ? null : (
                <TabsTab value="ai">
                  <SparklesIcon aria-hidden="true" />
                  {PAGE_LABELS.ai}
                </TabsTab>
              )}
              {settings === undefined ? null : (
                <TabsTab value="data">
                  <DatabaseIcon aria-hidden="true" />
                  {PAGE_LABELS.data}
                </TabsTab>
              )}
              {settingsAccounts.length === 0 ? null : (
                // The account tabs name themselves by address; the heading
                // only groups them for the eye, as a tablist holds only tabs.
                <div
                  aria-hidden="true"
                  className="text-muted-foreground px-2 pt-4 pb-1 text-xs font-medium"
                >
                  Accounts
                </div>
              )}
              {settingsAccounts.map((account) => (
                <TabsTab
                  key={account.email}
                  title={account.email}
                  value={toAccountSettingsPage(account.email)}
                >
                  <AccountProviderIcon
                    className="size-4"
                    provider={account.provider}
                  />
                  <span className="min-w-0 truncate">{account.email}</span>
                </TabsTab>
              ))}
            </TabsList>
            {accountsApi === undefined ? null : (
              <Button
                className="text-muted-foreground hover:text-foreground h-8 justify-start gap-2.5 px-2 text-[13px] font-normal"
                onClick={() => {
                  void openAccountSetup();
                }}
                type="button"
                variant="ghost"
              >
                <PlusIcon aria-hidden="true" />
                Add account
              </Button>
            )}
          </div>
        </div>

        <div className="flex min-w-0 flex-1 flex-col">
          <div className="flex h-12 shrink-0 items-center gap-2 border-b pr-2 pl-6 md:pl-10">
            <DialogTitle className="text-muted-foreground text-sm font-normal">
              Settings
            </DialogTitle>
            <span aria-hidden="true" className="text-muted-foreground">
              /
            </span>
            <span className="min-w-0 truncate font-medium">
              {getSettingsPageLabel(page)}
            </span>
            <DialogClose
              aria-label="Close settings"
              render={
                <Button className="ml-auto" size="icon" variant="ghost" />
              }
            >
              <XIcon aria-hidden="true" />
            </DialogClose>
          </div>

          <TabsPanel className={panelClassName} value="general">
            <SettingsGeneralPage />
          </TabsPanel>
          <TabsPanel className="flex min-h-0 flex-1 flex-col" value="shortcuts">
            <SettingsShortcutsPage
              filter={shortcutFilter}
              onFilterChange={setShortcutFilter}
              onViewChange={setShortcutView}
              view={shortcutView}
            />
          </TabsPanel>
          {ai === undefined ? null : (
            <TabsPanel className={panelClassName} value="ai">
              <SettingsAiPage />
            </TabsPanel>
          )}
          {settings === undefined ? null : (
            <TabsPanel className={panelClassName} value="data">
              <SettingsDataPage
                appSettingsApi={appSettings}
                settingsApi={settings}
              />
            </TabsPanel>
          )}
          {accountsApi === undefined
            ? null
            : settingsAccounts.map((account) => (
                <TabsPanel
                  className={panelClassName}
                  key={account.email}
                  value={toAccountSettingsPage(account.email)}
                >
                  <SettingsAccountPage
                    account={account}
                    accountsApi={accountsApi}
                    mailApi={mail}
                    settingsApi={settings}
                  />
                </TabsPanel>
              ))}
        </div>
      </Tabs>
    </SettingsSearchTargetContext.Provider>
  );
};

/**
 * Settings, in a dialog over the window. A column of app and account
 * pages sits beside the selected page, under a
 * search that finds any page or setting and leads to it. The selected page is
 * kept while the window is open, so Settings reopens where it was left, and
 * only in memory, so a disconnected account's address isn't kept.
 */
const SettingsDialog = ({
  controller,
}: {
  readonly controller: DialogController;
}) => {
  const [selectedPage, setSelectedPage] = useState<SettingsPage>("general");
  const [startAtFilter, setStartAtFilter] = useState(false);
  const navRef = useRef<HTMLDivElement>(null);

  useAppCommand("app.openShortcuts", () => {
    setStartAtFilter(true);
    setSelectedPage("shortcuts");
    controller.setOpen(true, { reason: "shortcut" });
  });

  return (
    <Dialog
      controller={controller}
      onOpenChange={(open) => {
        if (!open) {
          setStartAtFilter(false);
        }
      }}
    >
      <DialogContent
        className="bg-background flex h-[calc(100svh-2*(var(--app-titlebar-height)+0.75rem))] max-h-[54rem] w-[calc(100vw-3rem)] max-w-6xl gap-0 overflow-hidden p-0 text-sm [-webkit-app-region:no-drag] sm:max-w-6xl"
        // Opening Shortcuts directly starts a lookup. Ordinary Settings
        // opens on the selected tab so arrows can change pages immediately.
        initialFocus={
          startAtFilter
            ? "[data-shortcut-filter]"
            : () =>
                navRef.current?.querySelector<HTMLElement>(
                  '[role="tab"][aria-selected="true"]'
                )
        }
        showCloseButton={false}
      >
        <SettingsDialogBody
          navRef={navRef}
          onSelectPage={setSelectedPage}
          selectedPage={selectedPage}
        />
      </DialogContent>
    </Dialog>
  );
};

export default SettingsDialog;
