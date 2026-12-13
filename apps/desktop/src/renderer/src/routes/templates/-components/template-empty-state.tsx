import { FileTextIcon, PlusIcon } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Kbd } from "@/components/ui/kbd";
import { getHotkeyAriaLabel, HotkeyHint } from "@/hotkeys";

interface TemplateEmptyStateProps {
  readonly isLoading: boolean;
  readonly onCreate: () => void;
  readonly templateCount: number;
}

const TemplateEmptyState = ({
  isLoading,
  onCreate,
  templateCount,
}: TemplateEmptyStateProps) => {
  if (isLoading) {
    return null;
  }

  if (templateCount > 0) {
    return (
      <Empty className="border-0">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <FileTextIcon />
          </EmptyMedia>
          <EmptyTitle>Select a template</EmptyTitle>
          <EmptyDescription>
            Choose a template to edit or create a new one.
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  }

  return (
    <Empty className="border-0">
      <EmptyHeader>
        <EmptyMedia variant="icon">
          <FileTextIcon />
        </EmptyMedia>
        <EmptyTitle>No templates yet</EmptyTitle>
        <EmptyDescription>
          Save a message here, then type <Kbd>/</Kbd> in a new email to insert
          it.
        </EmptyDescription>
      </EmptyHeader>
      <EmptyContent>
        <Button
          aria-keyshortcuts={getHotkeyAriaLabel("templates.new")}
          onClick={onCreate}
          type="button"
          variant="secondary"
        >
          <PlusIcon />
          New template
          <HotkeyHint className="ml-2" command="templates.new" />
        </Button>
      </EmptyContent>
    </Empty>
  );
};

export default TemplateEmptyState;
