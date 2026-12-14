import { PlusIcon } from "lucide-react";

import { openAccountSetup } from "@/components/accounts/open-account-setup";
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { HotkeyHint, useAppCommand, useHotkey } from "@/hotkeys";
import { getRuntimeCapabilities } from "@/platform/desktop";

/**
 * Opens the Add account window from the trailing end of the sidebar footer,
 * after any update button, styled like the workspace buttons beside it.
 * Absent where the runtime has no account capability, such as the web
 * fallback.
 */
const SidebarAddAccountButton = () => {
  const { accounts } = getRuntimeCapabilities();
  const add = useHotkey("app.addAccount");
  useAppCommand("app.addAccount", openAccountSetup, {
    enabled: accounts !== undefined,
  });

  if (accounts === undefined) {
    return null;
  }

  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            aria-keyshortcuts={add.aria}
            aria-label={add.label}
            className="text-muted-foreground hover:text-foreground"
            onClick={() => {
              void openAccountSetup();
            }}
            size="icon-lg"
            type="button"
            variant="ghost"
          >
            <PlusIcon className="stroke-[1.8]" />
          </Button>
        }
      />
      <TooltipContent className="flex items-center gap-2" side="top">
        {add.label}
        <HotkeyHint command="app.addAccount" />
      </TooltipContent>
    </Tooltip>
  );
};

export default SidebarAddAccountButton;
