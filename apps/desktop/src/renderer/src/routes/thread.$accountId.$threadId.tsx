import { createFileRoute } from "@tanstack/react-router";

import MailThreadView from "@/components/mail/thread-view";
import { useHotkeyLayer } from "@/hotkeys";
import { useThreadActions } from "@/mail/use-thread-actions";

export const Route = createFileRoute("/thread/$accountId/$threadId")({
  component: ThreadWindowRoute,
});

function closeWindow(): void {
  window.close();
}

function ThreadWindowRoute() {
  const { accountId, threadId } = Route.useParams();
  // Closing this window is how its actions leave the conversation, and a
  // closed window cannot report a failure: it closes once the server agrees.
  const actions = useThreadActions({ leaveAfterConfirmation: true });

  useHotkeyLayer("thread", true);

  return (
    <div className="bg-background min-h-full [scrollbar-gutter:stable] overflow-x-hidden overflow-y-auto">
      <MailThreadView
        accountId={accountId}
        actions={actions}
        closeLabel="Close window"
        onClose={closeWindow}
        showCloseButton={false}
        threadId={threadId}
      />
    </div>
  );
}
