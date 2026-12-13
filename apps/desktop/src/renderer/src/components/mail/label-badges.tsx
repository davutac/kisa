import type { ReactNode } from "react";

import MailLabelBadge from "@/components/mail/mail-label-badge";
import { Badge } from "@/components/ui/badge";
import {
  formatLabel,
  isSystemLabel,
  sortLabelNames,
  filterVisibleLabels,
} from "@/mail/label";
import { normalizeMailboxLabelName } from "@/mail/mailbox-labels";
import { useAccountSettings } from "@/state/account-settings";
import { useLabelColors } from "@/state/labels";

const COMPACT_LABEL_LIMIT = 2;

// A label place spans accounts whose label names differ only in case, so user
// labels compare without it; a system id never matches a user label.
const isOmittedLabel = (label: string, omitLabel: string | undefined) =>
  omitLabel !== undefined &&
  (label === omitLabel ||
    (!isSystemLabel(label) &&
      !isSystemLabel(omitLabel) &&
      normalizeMailboxLabelName(label) ===
        normalizeMailboxLabelName(omitLabel)));

interface MailLabelBadgesProps {
  accountId: string;
  empty?: ReactNode;
  labels: readonly string[];
  /** A label implied by where the badges are shown, such as the mailbox. */
  omitLabel?: string;
  onRemoveLabel?: (label: string) => void;
  removableLabels?: ReadonlySet<string>;
  size?: "compact" | "default";
}

const MailLabelBadges = ({
  accountId,
  empty = null,
  labels,
  omitLabel,
  onRemoveLabel,
  removableLabels,
  size = "default",
}: MailLabelBadgesProps) => {
  const { showSystemLabels } = useAccountSettings(accountId);
  const colorsByName = useLabelColors(accountId, labels);

  // The list already shows these states with the unread dot, star and
  // paper plane. The open conversation keeps its full set of labels.
  const visibleLabels = sortLabelNames(
    filterVisibleLabels(labels, showSystemLabels).filter(
      (label) =>
        !isOmittedLabel(label, omitLabel) &&
        (size !== "compact" ||
          (label !== "UNREAD" && label !== "STARRED" && label !== "SENT"))
    )
  );

  if (visibleLabels.length === 0) {
    return empty;
  }

  const shown =
    size === "compact"
      ? visibleLabels.slice(0, COMPACT_LABEL_LIMIT)
      : visibleLabels;

  const badges = shown.map((label) => {
    const canRemove =
      onRemoveLabel !== undefined && removableLabels?.has(label) === true;

    return (
      <MailLabelBadge
        className={size === "compact" ? "min-w-0 shrink" : undefined}
        color={colorsByName.get(label)}
        key={label}
        label={formatLabel(label)}
        onRemove={canRemove ? () => onRemoveLabel(label) : undefined}
      />
    );
  });

  if (size !== "compact") {
    return badges;
  }

  const remaining = visibleLabels.length - shown.length;

  return (
    <span className="flex max-w-[42%] min-w-0 shrink-0 items-center gap-1">
      {badges}
      {remaining > 0 ? (
        <Badge variant="count">
          <span aria-hidden="true">+{remaining}</span>
          <span className="sr-only">
            {remaining} more {remaining === 1 ? "label" : "labels"}
          </span>
        </Badge>
      ) : null}
    </span>
  );
};

export default MailLabelBadges;
