import { useLayoutEffect, useRef } from "react";

import { toast } from "@/components/ui/toast";
import { useAppCommand, useHotkey } from "@/hotkeys";
import {
  getThreadSelectionKey,
  selectionLimitMessage,
} from "@/mail/thread-selection";
import { useOpenThread } from "@/mail/use-open-thread";
import { getWindowApi } from "@/platform/desktop";
import type { MailListController } from "@/primitives/mail-list";
import type { MailThreadSummary } from "@/shared/ipc/mail";
import { useOpenThreadId } from "@/state/mailbox";

interface ConversationNavigation {
  readonly hasCheckedThreads: boolean;
  readonly list: MailListController;
  readonly selectedThread: MailThreadSummary | undefined;
  readonly threadKeys: readonly string[];
  readonly threadsByKey: ReadonlyMap<
    string,
    { index: number; thread: MailThreadSummary }
  >;
}

export const useConversationNavigation = ({
  hasCheckedThreads,
  list,
  selectedThread,
  threadKeys,
  threadsByKey,
}: ConversationNavigation) => {
  const openThread = useOpenThread();
  const openThreadId = useOpenThreadId();
  const canOpen = selectedThread !== undefined && !hasCheckedThreads;
  const canPopOut = canOpen && getWindowApi() !== undefined;

  const selectAll = useHotkey(
    threadKeys.length > 0 ? "mailbox.selectAll" : undefined
  );

  const open = useHotkey(
    canOpen ? "mailbox.openThread" : undefined,
    canPopOut ? "mailbox.popout" : undefined
  );

  // Opening a conversation can remove it from an unread-only list. Keep
  // its last neighbors, but only open one still in this exact result set.
  const neighbors = useRef<{
    from: string;
    next?: string;
    previous?: string;
  } | null>(null);

  useLayoutEffect(() => {
    if (openThreadId === null) {
      // The list was inert while the reader covered it. Return to the row
      // unless focus has moved elsewhere, for example to the search field.
      if (
        neighbors.current &&
        selectedThread &&
        document.activeElement === document.body
      ) {
        list.focusCurrent();
      }

      neighbors.current = null;

      return;
    }

    const index = threadsByKey.get(openThreadId)?.index;

    if (index !== undefined) {
      neighbors.current = {
        from: openThreadId,
        next: threadKeys[index + 1],
        previous: threadKeys[index - 1],
      };
    }
  }, [list, openThreadId, selectedThread, threadKeys, threadsByKey]);

  const moveConversation = (direction: "next" | "previous") => {
    const adjacent = neighbors.current;

    if (adjacent?.from !== openThreadId) {
      return;
    }

    const key = adjacent[direction];
    const target = key === undefined ? undefined : threadsByKey.get(key);

    if (target !== undefined) {
      list.reveal(target.index);
      openThread(target.thread, "inline");
    }
  };

  useAppCommand("thread.nextConversation", () => moveConversation("next"));
  useAppCommand("thread.previousConversation", () =>
    moveConversation("previous")
  );

  useAppCommand(
    "mailbox.selectAll",
    () => {
      const problem = selectionLimitMessage(threadKeys.length);

      if (problem) {
        toast.error(problem);

        return;
      }

      list.selectAll();
    },
    { enabled: threadKeys.length > 0 }
  );
  useAppCommand(
    "mailbox.nextThread",
    () => {
      list.move(1);
    },
    { enabled: threadKeys.length > 0 }
  );
  useAppCommand(
    "mailbox.previousThread",
    () => {
      list.move(-1);
    },
    { enabled: threadKeys.length > 0 }
  );
  useAppCommand("mailbox.clearSelection", () => {
    list.clear();
  });
  useAppCommand(
    "mailbox.toggleThreadSelection",
    () => {
      if (selectedThread !== undefined) {
        list.toggle(getThreadSelectionKey(selectedThread));
      }
    },
    { enabled: selectedThread !== undefined }
  );
  useAppCommand(
    "mailbox.openThread",
    () => {
      if (selectedThread !== undefined) {
        openThread(selectedThread);
      }
    },
    { enabled: canOpen }
  );
  useAppCommand(
    "mailbox.popout",
    () => {
      if (selectedThread !== undefined) {
        openThread(selectedThread, "window");
      }
    },
    { enabled: canPopOut }
  );

  return {
    isCovered: openThreadId !== null,
    openThread,
    openShortcut: open.aria,
    selectAllShortcut: selectAll.aria,
  };
};
