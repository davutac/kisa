import { useLocation, useNavigate } from "@tanstack/react-router";

import { retainMailboxThreadsSnapshotsForAccounts } from "@/mail/mailbox-cache";
import type { MailboxPlace } from "@/mail/mailbox-place";
import { requestMailboxReload } from "@/mail/mailbox-reload";
import { useAccounts } from "@/state/accounts";
import { useIsMailSearchActive, useMailSearchStore } from "@/state/mail-search";
import { useMailboxStore } from "@/state/mailbox";

export interface MailboxNavigation {
  /** Shows one account's inbox, reloading it when already shown. */
  openAccount: (accountEmail: string) => void;
  /** Shows the combined inbox, reloading it when already shown. */
  openAllAccounts: () => void;
  /** Returns to the current scope's Inbox, leaving any search results. */
  openInbox: () => void;
  /** Shows one mailbox or label for an account, or every account with `null`. */
  openMailbox: (accountId: string | null, mailbox: MailboxPlace) => void;
}

/**
 * Account-scope navigation, shared by the sidebar's rows and their hotkeys
 * so both routes through it behave identically.
 */
export const useMailboxNavigation = (): MailboxNavigation => {
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const accounts = useAccounts();
  const mailbox = useMailboxStore((state) => state.mailbox);
  const openThreadId = useMailboxStore((state) => state.openThreadId);
  const selectedAccountId = useMailboxStore((state) => state.selectedAccountId);
  const closeThread = useMailboxStore((state) => state.closeThread);
  const selectAccount = useMailboxStore((state) => state.selectAccount);
  const selectInbox = useMailboxStore((state) => state.selectInbox);
  const selectMailbox = useMailboxStore((state) => state.selectMailbox);
  const isMailSearchActive = useIsMailSearchActive();
  const exitSearch = useMailSearchStore((state) => state.exit);
  const isMailboxRoute = pathname === "/";

  const showMailbox = (): void => {
    if (!isMailboxRoute) {
      void navigate({ to: "/" });
    }
  };

  const retainScope = (accountId: string | null): void => {
    retainMailboxThreadsSnapshotsForAccounts(
      accountId === null ? accounts.map(({ email }) => email) : [accountId]
    );
  };

  const isShowingInbox = (accountId: string | null): boolean =>
    isMailboxRoute &&
    selectedAccountId === accountId &&
    mailbox === "inbox" &&
    openThreadId === null;

  // Opening the Inbox a conversation is open over goes back to it, as Escape
  // does: the list keeps its filter, selection, and scroll.
  const isReadingOverInbox = (accountId: string | null): boolean =>
    isMailboxRoute &&
    selectedAccountId === accountId &&
    mailbox === "inbox" &&
    openThreadId !== null;

  const selectAccountScope = (accountId: string | null): void => {
    if (isMailSearchActive) {
      selectAccount(accountId);

      return;
    }

    selectInbox(accountId);
  };

  const openScope = (accountId: string | null): void => {
    if (isReadingOverInbox(accountId)) {
      closeThread();

      return;
    }

    if (!isMailSearchActive && isShowingInbox(accountId)) {
      requestMailboxReload();

      return;
    }

    retainScope(accountId);
    selectAccountScope(accountId);
    showMailbox();
  };

  return {
    openAccount: openScope,
    openAllAccounts: () => openScope(null),
    openInbox: () => {
      const current = accounts.some(({ email }) => email === selectedAccountId)
        ? selectedAccountId
        : null;

      if (isMailSearchActive) {
        exitSearch();
        selectInbox(current);
        showMailbox();

        return;
      }

      openScope(current);
    },
    openMailbox: (accountId, nextMailbox) => {
      if (accountId !== selectedAccountId) {
        retainScope(accountId);
      }

      selectMailbox(accountId, nextMailbox);
      showMailbox();
    },
  };
};
