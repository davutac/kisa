import { GripVerticalIcon, PlusIcon, Trash2Icon } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@/components/ui/menu";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  SortableList,
  SortableListHandle,
  SortableListItem,
} from "@/primitives/sortable-list";
import {
  MAX_SIGNATURE_ITEM_LABEL_LENGTH,
  MAX_SIGNATURE_ITEM_VALUE_LENGTH,
  MAX_SIGNATURE_ITEMS,
  normalizeSignatureUrl,
} from "@/shared/email-signature";
import type {
  SignatureItem,
  SignatureItemKind,
} from "@/shared/email-signature";

import { SignatureSection } from "./signature-controls";

const KIND_LABELS: Record<SignatureItemKind, string> = {
  email: "Email",
  link: "Link",
  phone: "Phone",
  text: "Text",
};

const KIND_OPTIONS: readonly SignatureItemKind[] = [
  "link",
  "email",
  "phone",
  "text",
];

const QUICK_LINK_PRESETS: readonly {
  readonly label: string;
  readonly placeholder: string;
  readonly title: string;
}[] = [
  { label: "GitHub", placeholder: "https://github.com/", title: "GitHub" },
  {
    label: "LinkedIn",
    placeholder: "https://linkedin.com/in/",
    title: "LinkedIn",
  },
  { label: "X", placeholder: "https://x.com/", title: "X" },
  {
    label: "Book a call",
    placeholder: "https://cal.com/",
    title: "Booking link",
  },
];

interface SignatureItemsEditorProps {
  readonly accountEmail: string;
  readonly disabled: boolean;
  readonly items: readonly SignatureItem[];
  readonly onChange: (items: readonly SignatureItem[]) => void;
}

const getValuePlaceholder = (item: SignatureItem): string => {
  switch (item.kind) {
    case "link": {
      const preset = QUICK_LINK_PRESETS.find(
        (candidate) => candidate.label === item.label
      );

      return preset?.placeholder ?? "https://example.com";
    }

    case "email": {
      return "you@example.com";
    }

    case "phone": {
      return "+1 555 0100";
    }

    case "text": {
      return "San Francisco · PT";
    }

    default: {
      return "";
    }
  }
};

const isSignatureItemKind = (value: string): value is SignatureItemKind =>
  KIND_OPTIONS.some((kind) => kind === value);

const SignatureItemsEditor = ({
  accountEmail,
  disabled,
  items,
  onChange,
}: SignatureItemsEditorProps) => {
  const canAdd = items.length < MAX_SIGNATURE_ITEMS;

  const addItem = (kind: SignatureItemKind, label = "", value = ""): void => {
    if (!canAdd) {
      return;
    }

    onChange([
      ...items,
      {
        id: crypto.randomUUID(),
        kind,
        label,
        value,
      },
    ]);
  };

  const updateItem = (id: string, patch: Partial<SignatureItem>): void => {
    onChange(
      items.map((item) => (item.id === id ? { ...item, ...patch } : item))
    );
  };

  const removeItem = (id: string): void => {
    onChange(items.filter((item) => item.id !== id));
  };

  const reorderItems = (nextIds: readonly string[]): void => {
    const byId = new Map(items.map((item) => [item.id, item]));

    const reordered = nextIds.flatMap((id) => {
      const found = byId.get(id);

      return found === undefined ? [] : [found];
    });

    if (reordered.length === items.length) {
      onChange(reordered);
    }
  };

  return (
    <SignatureSection
      action={
        <Menu>
          <MenuTrigger
            disabled={disabled || !canAdd}
            render={<Button size="sm" type="button" variant="secondary" />}
          >
            <PlusIcon aria-hidden="true" />
            Add item
          </MenuTrigger>
          <MenuContent align="end" className="w-44">
            <MenuItem onSelect={() => addItem("link", "Website", "")}>
              Website link
            </MenuItem>
            <MenuItem onSelect={() => addItem("email", "", accountEmail)}>
              Email address
            </MenuItem>
            <MenuItem onSelect={() => addItem("phone", "", "")}>
              Phone number
            </MenuItem>
            <MenuItem onSelect={() => addItem("text", "", "")}>
              Plain text
            </MenuItem>
            <MenuSeparator />
            {QUICK_LINK_PRESETS.map((preset) => (
              <MenuItem
                key={preset.label}
                onSelect={() => addItem("link", preset.label, "")}
              >
                {preset.title}
              </MenuItem>
            ))}
          </MenuContent>
        </Menu>
      }
      title="Info & links"
    >
      {items.length === 0 ? (
        <p className="text-muted-foreground text-xs">
          Add a website, your email, a phone number or social links. They appear
          in this order, separated by dots.
        </p>
      ) : (
        <SortableList
          aria-label="Signature info and links"
          className="grid gap-1.5"
          onValueChange={reorderItems}
          value={items.map((item) => item.id)}
        >
          {items.map((item, index) => {
            const isUrlInvalid =
              item.kind === "link" &&
              item.value.trim().length > 0 &&
              normalizeSignatureUrl(item.value) === undefined;

            const itemLabel =
              item.label.trim() ||
              item.value.trim() ||
              `${KIND_LABELS[item.kind]} ${index + 1}`;

            return (
              <SortableListItem
                className="flex items-center gap-1.5 data-dragging:opacity-60"
                key={item.id}
                label={itemLabel}
                value={item.id}
              >
                <SortableListHandle
                  aria-label={`Reorder ${itemLabel}`}
                  className="text-muted-foreground hover:text-foreground focus-visible:ring-ring/30 flex size-6 shrink-0 cursor-grab items-center justify-center rounded outline-none focus-visible:ring-2 active:cursor-grabbing"
                >
                  <GripVerticalIcon aria-hidden="true" className="size-3.5" />
                </SortableListHandle>
                <Select
                  disabled={disabled}
                  onValueChange={(nextKind) => {
                    if (nextKind !== null && isSignatureItemKind(nextKind)) {
                      updateItem(item.id, { kind: nextKind });
                    }
                  }}
                  value={item.kind}
                >
                  <SelectTrigger
                    aria-label={`Type for ${itemLabel}`}
                    className="w-20 shrink-0"
                  >
                    <SelectValue>{KIND_LABELS[item.kind]}</SelectValue>
                  </SelectTrigger>
                  <SelectContent>
                    {KIND_OPTIONS.map((kind) => (
                      <SelectItem key={kind} value={kind}>
                        {KIND_LABELS[kind]}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
                {item.kind === "link" ? (
                  <>
                    <Input
                      aria-label={`Label for link ${index + 1}`}
                      className="w-24 shrink-0"
                      disabled={disabled}
                      maxLength={MAX_SIGNATURE_ITEM_LABEL_LENGTH}
                      onChange={(event) =>
                        updateItem(item.id, {
                          label: event.currentTarget.value,
                        })
                      }
                      placeholder="Label"
                      value={item.label}
                    />
                    <Input
                      aria-invalid={isUrlInvalid}
                      aria-label={`URL for link ${index + 1}`}
                      className="min-w-0 flex-1"
                      disabled={disabled}
                      maxLength={MAX_SIGNATURE_ITEM_VALUE_LENGTH}
                      onChange={(event) =>
                        updateItem(item.id, {
                          value: event.currentTarget.value,
                        })
                      }
                      placeholder={getValuePlaceholder(item)}
                      value={item.value}
                    />
                  </>
                ) : (
                  <Input
                    aria-label={`${KIND_LABELS[item.kind]} ${index + 1}`}
                    className="min-w-0 flex-1"
                    disabled={disabled}
                    maxLength={MAX_SIGNATURE_ITEM_VALUE_LENGTH}
                    onChange={(event) =>
                      updateItem(item.id, { value: event.currentTarget.value })
                    }
                    placeholder={getValuePlaceholder(item)}
                    value={item.value}
                  />
                )}
                <Button
                  aria-label={`Remove ${itemLabel}`}
                  disabled={disabled}
                  onClick={() => removeItem(item.id)}
                  size="icon"
                  title="Remove item"
                  type="button"
                  variant="ghost"
                >
                  <Trash2Icon aria-hidden="true" />
                </Button>
              </SortableListItem>
            );
          })}
        </SortableList>
      )}
    </SignatureSection>
  );
};

export default SignatureItemsEditor;
