import {
  ArrowLeftIcon,
  ArrowRightIcon,
  ChevronRightIcon,
  FilesIcon,
  HouseIcon,
  ListFilterIcon,
  PanelLeftCloseIcon,
  PlusIcon,
  SearchIcon,
  SendIcon,
  SettingsIcon,
  ShieldAlertIcon,
  SquarePenIcon,
  StarIcon,
  TagIcon,
  TagsIcon,
  Trash2Icon,
  XIcon,
} from "lucide-react";
import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

import { accounts, labels } from "./mail";
import { IconButton, Plain, ProviderIcon, type Send } from "./parts";
import {
  isSamePlace,
  placeName,
  unreadIn,
  viewOf,
  type Mailbox,
  type Place,
  type State,
} from "./state";

const inbox: Place = { mailbox: "Inbox" };

const mailboxes: { icon: typeof StarIcon; name: Mailbox }[] = [
  { icon: StarIcon, name: "Starred" },
  { icon: SendIcon, name: "Sent" },
  { icon: ShieldAlertIcon, name: "Spam" },
  { icon: Trash2Icon, name: "Trash" },
];

const Row = ({
  children,
  className,
  count = 0,
  fold,
  isCurrent = false,
  name,
  onClick,
}: {
  children: ReactNode;
  className?: string;
  count?: number;
  fold?: { isOpen: boolean; onClick: () => void };
  isCurrent?: boolean;
  name: string;
  onClick: () => void;
}) => (
  <div
    className={cn(
      "relative rounded-md text-[13px] text-sidebar-foreground/75 transition-colors hover:bg-sidebar-accent/60",
      isCurrent && "bg-sidebar-accent font-medium text-sidebar-accent-foreground hover:bg-sidebar-accent"
    )}
  >
    <Plain
      aria-current={isCurrent ? "page" : undefined}
      className={cn(
        "flex h-8 w-full items-center gap-2.5 rounded-md px-2 text-start",
        fold && "pe-8",
        className
      )}
      onClick={onClick}
    >
      {children}
      <span className="min-w-0 flex-1 truncate">{name}</span>
      {count > 0 ? (
        <span className="inline-flex h-4 min-w-4 shrink-0 items-center justify-center rounded-full bg-sidebar-foreground/10 px-1 text-[10px] font-medium tabular-nums text-sidebar-foreground/80">
          {count}
          <span className="sr-only"> unread</span>
        </span>
      ) : null}
    </Plain>
    {fold ? (
      <Plain
        aria-expanded={fold.isOpen}
        aria-label={`${fold.isOpen ? "Collapse" : "Expand"} ${name}`}
        className="absolute end-0 top-0 grid h-8 w-8 place-items-center rounded-md text-muted-foreground hover:text-foreground"
        onClick={fold.onClick}
      >
        <ChevronRightIcon
          aria-hidden="true"
          className={cn("size-3.5 transition-transform", fold.isOpen && "rotate-90")}
        />
      </Plain>
    ) : null}
  </div>
);

/** The app has these too, but a demo has nothing to put behind them. */
const elsewhere = (send: Send, text: string) => () =>
  send({
    notice: { detail: text, link: { href: "#download", label: "Download" }, text: "Not in this demo" },
    type: "notice",
  });

export const Sidebar = ({ send, state }: { send: Send; state: State }) => {
  const view = viewOf(state);
  const isCurrent = (account: string | null, place: Place) =>
    !view.isWriting && view.account === account && isSamePlace(view.place, place);
  const go = (account: string | null, place: Place) => () =>
    send({ to: { account, place }, type: "go" });
  const place = isSamePlace(view.place, inbox) ? "all mail" : placeName(view.place);

  return (
    <div
      className={cn(
        "flex w-66 shrink-0 flex-col border-e border-sidebar-border bg-sidebar text-sidebar-foreground transition-[margin] duration-200 ease-out motion-reduce:transition-none",
        // It is visible at once when it comes back, so that its search can take the keyboard.
        !state.hasSidebar && "invisible -ms-66 transition-[margin,visibility]"
      )}
    >
      <div className="flex h-10.5 shrink-0 items-center gap-1 pe-2 ps-20">
        <IconButton
          className="size-7"
          icon={PanelLeftCloseIcon}
          label="Hide sidebar"
          onClick={() => send({ type: "sidebar" })}
        />
        <span className="shrink-0 px-1 text-[13px] font-semibold whitespace-nowrap">Kisa</span>
        <span className="ms-auto flex items-center">
          <History send={send} state={state} />
        </span>
      </div>

      <div className="mb-2 mt-1 flex h-8 shrink-0 items-center gap-1 px-2">
        <label
          className={cn(
            "flex h-8 min-w-0 flex-1 items-center gap-2.5 rounded-md px-2 text-[13px] text-muted-foreground transition-colors focus-within:bg-foreground/7 hover:bg-foreground/7",
            state.query && "bg-foreground/7"
          )}
          title="Search mail (/)"
        >
          <SearchIcon aria-hidden="true" className="size-4 shrink-0 stroke-[1.8]" />
          <input
            aria-label="Search mail"
            autoComplete="off"
            className="min-w-0 flex-1 bg-transparent text-foreground outline-none placeholder:text-muted-foreground"
            data-search
            onChange={({ target }) => send({ query: target.value, type: "search" })}
            placeholder={`Search ${place}`}
            spellCheck={false}
            value={state.query}
          />
          {state.query ? (
            <Plain
              aria-label="Clear search results"
              className="grid size-4 shrink-0 place-items-center rounded-sm hover:text-foreground"
              onClick={() => send({ query: "", type: "search" })}
            >
              <XIcon aria-hidden="true" className="size-3" />
            </Plain>
          ) : null}
        </label>
        <IconButton
          aria-pressed={state.unreadOnly}
          className={cn(
            state.unreadOnly &&
              "bg-primary text-primary-foreground enabled:hover:bg-primary/85 enabled:hover:text-primary-foreground"
          )}
          icon={ListFilterIcon}
          label="Toggle unread filter"
          onClick={() => send({ type: "unread" })}
          shortcut="U"
        />
        <IconButton
          className={cn(view.isWriting && "bg-sidebar-accent text-foreground")}
          icon={SquarePenIcon}
          label="New email"
          onClick={() => send({ type: "write" })}
          shortcut="C"
        />
      </div>

      <nav
        aria-label="Mailboxes in the demo"
        className="min-h-0 flex-1 overflow-hidden px-2 pb-2 scrollbar-thin scrollbar-thumb-foreground/20 scrollbar-track-transparent group-data-engaged/demo:overflow-y-auto"
      >
        <ul className="flex flex-col gap-0.5">
          <li>
            <Row isCurrent={isCurrent(null, inbox)} name="All accounts" onClick={go(null, inbox)}>
              <HouseIcon aria-hidden="true" className="size-4 shrink-0" />
            </Row>
          </li>
          {accounts.map(({ email }) => {
            const isExpanded = state.expanded.includes(email);
            const hasLabels = state.threads.some(
              (thread) => thread.account === email && thread.labels
            );
            return (
              <li key={email}>
                <Row
                  count={unreadIn(state.threads, email)}
                  fold={{
                    isOpen: isExpanded,
                    onClick: () => send({ account: email, type: "expand" }),
                  }}
                  isCurrent={isCurrent(email, inbox)}
                  name={email}
                  onClick={go(email, inbox)}
                >
                  <ProviderIcon account={email} />
                </Row>
                {isExpanded ? (
                  <ul className="flex flex-col gap-0.5 py-0.5">
                    {mailboxes.map(({ icon: Icon, name }) => (
                      <li key={name}>
                        <Row
                          className="ps-7"
                          isCurrent={isCurrent(email, { mailbox: name })}
                          name={name}
                          onClick={go(email, { mailbox: name })}
                        >
                          <Icon aria-hidden="true" className="size-4 shrink-0" />
                        </Row>
                      </li>
                    ))}
                    {hasLabels ? (
                      <li>
                        <Row
                          className="ps-7"
                          fold={{
                            isOpen: state.hasLabelsOpen,
                            onClick: () => send({ type: "labels" }),
                          }}
                          name="Labels"
                          onClick={() => send({ type: "labels" })}
                        >
                          <TagsIcon aria-hidden="true" className="size-4 shrink-0" />
                        </Row>
                        {state.hasLabelsOpen ? (
                          <ul className="flex flex-col gap-0.5 pt-0.5">
                            {labels.map(({ background, name }) => (
                              <li key={name}>
                                <Row
                                  className="ps-10.5"
                                  count={unreadIn(state.threads, email, name)}
                                  isCurrent={isCurrent(email, { label: name })}
                                  name={name}
                                  onClick={go(email, { label: name })}
                                >
                                  <TagIcon
                                    aria-hidden="true"
                                    className="size-4 shrink-0"
                                    style={{ color: background }}
                                  />
                                </Row>
                              </li>
                            ))}
                          </ul>
                        ) : null}
                      </li>
                    ) : null}
                  </ul>
                ) : null}
              </li>
            );
          })}
        </ul>
      </nav>

      <div className="flex shrink-0 items-center gap-1 px-2 pb-2 pt-1">
        <IconButton
          icon={SettingsIcon}
          label="Settings"
          onClick={elsewhere(send, "Settings are in the app.")}
        />
        <IconButton
          icon={FilesIcon}
          label="Templates"
          onClick={elsewhere(send, "Templates are in the app.")}
        />
        <IconButton
          className="ms-auto"
          icon={PlusIcon}
          label="Add account"
          onClick={elsewhere(send, "Add your own accounts in the app.")}
        />
      </div>
    </div>
  );
};

export const History = ({ send, state }: { send: Send; state: State }) => (
  <>
    <IconButton
      className="size-7"
      disabled={state.at === 0}
      icon={ArrowLeftIcon}
      label="Go back"
      onClick={() => send({ by: -1, type: "history" })}
    />
    <IconButton
      className="size-7"
      disabled={state.at === state.history.length - 1}
      icon={ArrowRightIcon}
      label="Go forward"
      onClick={() => send({ by: 1, type: "history" })}
    />
  </>
);
