import { useCallback, useEffect, useMemo, useRef } from "react";

import { useThreadConversationStore } from "@/components/mail/thread-conversation-store";
import { useAppCommand } from "@/hotkeys";
import { getAdjacentMessageId } from "@/mail/message-selection";
import type { MessageSelectionDirection } from "@/mail/message-selection";
import type { ThreadMessage } from "@/shared/ipc/mail";

export const useThreadMessageNavigation = (
  messages: readonly ThreadMessage[]
) => {
  const messageHeaderRefs = useRef(new Map<string, HTMLButtonElement>());

  const selectedMessageId = useThreadConversationStore(
    (state) => state.selectedMessageId
  );

  const isSelectedMessageExpanded = useThreadConversationStore((state) =>
    state.expandedMessageIds.has(state.selectedMessageId)
  );

  const openMessage = useThreadConversationStore((state) => state.openMessage);

  const toggleMessage = useThreadConversationStore(
    (state) => state.toggleMessage
  );

  const toggleAllMessages = useThreadConversationStore(
    (state) => state.toggleAllMessages
  );

  const reconcileMessages = useThreadConversationStore(
    (state) => state.reconcileMessages
  );

  const messageIds = useMemo(
    () => messages.map((message) => message.id),
    [messages]
  );

  useEffect(() => {
    reconcileMessages(messageIds);
  }, [messageIds, reconcileMessages]);

  const focusMessage = useCallback(
    (messageId: string, reveal = false): void => {
      requestAnimationFrame(() => {
        const header = messageHeaderRefs.current.get(messageId);
        header?.focus({ preventScroll: true });

        if (reveal) {
          header?.scrollIntoView({ behavior: "instant", block: "nearest" });
        }
      });
    },
    []
  );

  const registerMessageHeader = useCallback(
    (messageId: string, header: HTMLButtonElement | null): void => {
      if (header === null) {
        messageHeaderRefs.current.delete(messageId);

        return;
      }

      messageHeaderRefs.current.set(messageId, header);
    },
    []
  );

  const openAndFocusMessage = useCallback(
    (messageId: string): void => {
      openMessage(messageId);
      requestAnimationFrame(() => {
        const header = messageHeaderRefs.current.get(messageId);
        const article = header?.closest("article");

        if (header === undefined || article === undefined || article === null) {
          return;
        }

        header.focus({ preventScroll: true });
        article.scrollIntoView({ behavior: "instant", block: "start" });
      });
    },
    [openMessage]
  );

  const moveSelection = useCallback(
    (direction: MessageSelectionDirection): void => {
      const nextMessageId = getAdjacentMessageId(
        messageIds,
        selectedMessageId,
        direction
      );

      if (
        nextMessageId === null ||
        (nextMessageId === selectedMessageId && isSelectedMessageExpanded)
      ) {
        return;
      }

      openAndFocusMessage(nextMessageId);
    },
    [
      isSelectedMessageExpanded,
      messageIds,
      openAndFocusMessage,
      selectedMessageId,
    ]
  );

  useAppCommand("thread.toggleMessage", () => {
    if (isSelectedMessageExpanded) {
      toggleMessage(selectedMessageId);
      focusMessage(selectedMessageId, true);
    } else {
      openAndFocusMessage(selectedMessageId);
    }
  });
  useAppCommand("thread.toggleAllMessages", () => {
    toggleAllMessages(messageIds);
    focusMessage(selectedMessageId, true);
  });
  useAppCommand("thread.nextMessage", () => moveSelection(1), {
    enabled: messageIds.length > 0,
  });
  useAppCommand("thread.previousMessage", () => moveSelection(-1), {
    enabled: messageIds.length > 0,
  });

  const focusSelectedMessage = useCallback(
    (): void => focusMessage(selectedMessageId),
    [focusMessage, selectedMessageId]
  );

  return {
    focusSelectedMessage,
    registerMessageHeader,
    selectedMessageId,
    showMessage: openAndFocusMessage,
  };
};
