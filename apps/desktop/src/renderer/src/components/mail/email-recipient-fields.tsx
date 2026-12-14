import type { ReactNode, RefCallback } from "react";
import { useCallback, useId, useRef, useState } from "react";
import { flushSync } from "react-dom";

import EmailAddressInput from "@/components/mail/email-address-input";
import { InputGroupButton } from "@/components/ui/input-group";
import { useAppCommand, useHotkey } from "@/hotkeys";
import type { ComposerSendCommand, HotkeyCommandId } from "@/hotkeys";

export interface EmailRecipients {
  bcc: readonly string[];
  cc: readonly string[];
  to: readonly string[];
}

interface EmailRecipientFieldsProps {
  accountId: string;
  actions?: ReactNode;
  autoFocus?: boolean;
  disabled?: boolean;
  inputRefs?: Partial<Record<RecipientField, RefCallback<HTMLInputElement>>>;
  onChange: (recipients: EmailRecipients) => void;
  registerInvalidRecipient?: () => () => void;
  resetKey?: string;
  sendCommand?: ComposerSendCommand;
  suggestedAddresses?: readonly string[];
  value: EmailRecipients;
}

export type RecipientField = keyof EmailRecipients;

const NO_SUGGESTED_ADDRESSES: readonly string[] = [];

// Invalid text stays in its field after focus moves to the body. Keep
// both delivery buttons and shortcuts disabled until all such fields clear.
export const useRecipientValidation = () => {
  const [invalidCount, setInvalidCount] = useState(0);

  const registerInvalidRecipient = useCallback(() => {
    setInvalidCount((count) => count + 1);

    return () => setInvalidCount((count) => count - 1);
  }, []);

  return { hasInvalidRecipient: invalidCount > 0, registerInvalidRecipient };
};

const recipientScopes = {
  "composer.send": "composer",
  "threadComposer.send": "threadComposer",
} as const;

const useRecipientField = (
  command: HotkeyCommandId,
  disabled: boolean,
  externalRef?: RefCallback<HTMLInputElement>,
  reveal?: (visible: boolean) => void
) => {
  const shortcut = useHotkey(command);
  const inputRef = useRef<HTMLInputElement>(null);

  const ref = useCallback(
    (input: HTMLInputElement | null) => {
      inputRef.current = input;

      return externalRef?.(input);
    },
    [externalRef]
  );

  const focus = () => {
    if (inputRef.current === null && reveal !== undefined) {
      flushSync(() => reveal(true));
    }

    inputRef.current?.focus();
  };

  useAppCommand(command, focus, { enabled: !disabled });

  const toggle = (recipients: readonly string[]) => {
    // A partial address lives in the input until it can become a chip.
    // Keep it mounted so hiding Cc or Bcc cannot silently enable Send.
    if (recipients.length === 0 && inputRef.current?.value.trim() === "") {
      reveal?.(false);

      return;
    }

    focus();
  };

  return { ref, shortcut, toggle };
};

const EmailRecipientFields = ({
  accountId,
  actions,
  autoFocus = false,
  disabled = false,
  inputRefs,
  onChange,
  registerInvalidRecipient,
  resetKey,
  sendCommand,
  suggestedAddresses = NO_SUGGESTED_ADDRESSES,
  value,
}: EmailRecipientFieldsProps) => {
  const id = useId();
  const [showCc, setShowCc] = useState(value.cc.length > 0);
  const [showBcc, setShowBcc] = useState(value.bcc.length > 0);
  const isCcVisible = showCc || value.cc.length > 0;
  const isBccVisible = showBcc || value.bcc.length > 0;

  const scope =
    sendCommand === undefined ? "templates" : recipientScopes[sendCommand];

  const fields = {
    to: useRecipientField(`${scope}.focusTo`, disabled, inputRefs?.to),
    cc: useRecipientField(
      `${scope}.focusCc`,
      disabled,
      inputRefs?.cc,
      setShowCc
    ),
    bcc: useRecipientField(
      `${scope}.focusBcc`,
      disabled,
      inputRefs?.bcc,
      setShowBcc
    ),
  };

  const updateField = (
    field: RecipientField,
    fieldValue: readonly string[]
  ) => {
    onChange({ ...value, [field]: fieldValue });
  };

  const rememberVisibleField = (field: RecipientField): void => {
    if (field === "cc") {
      setShowCc(true);
    } else if (field === "bcc") {
      setShowBcc(true);
    }
  };

  const renderField = (field: RecipientField, label: "Bcc" | "Cc" | "To") => (
    <EmailAddressInput
      accountId={accountId}
      autoFocus={autoFocus && field === "to"}
      actions={
        field === "to" ? (
          <>
            <InputGroupButton
              aria-controls={`${id}-cc`}
              aria-expanded={isCcVisible}
              aria-keyshortcuts={fields.cc.shortcut.aria}
              disabled={disabled}
              onClick={() => fields.cc.toggle(value.cc)}
              title={fields.cc.shortcut.title()}
              variant={isCcVisible ? "secondary" : "ghost"}
            >
              Cc
            </InputGroupButton>
            <InputGroupButton
              aria-controls={`${id}-bcc`}
              aria-expanded={isBccVisible}
              aria-keyshortcuts={fields.bcc.shortcut.aria}
              disabled={disabled}
              onClick={() => fields.bcc.toggle(value.bcc)}
              title={fields.bcc.shortcut.title()}
              variant={isBccVisible ? "secondary" : "ghost"}
            >
              Bcc
            </InputGroupButton>
            {actions}
          </>
        ) : undefined
      }
      id={`${id}-${field}`}
      inputRef={fields[field].ref}
      shortcut={fields[field].shortcut.aria}
      key={`${field}:${resetKey ?? "stable"}`}
      label={label}
      disabled={disabled}
      onChange={(addresses) => updateField(field, addresses)}
      onFocus={field === "to" ? undefined : () => rememberVisibleField(field)}
      registerInvalidRecipient={registerInvalidRecipient}
      sendCommand={sendCommand}
      suggestedAddresses={suggestedAddresses}
      value={value[field]}
    />
  );

  return (
    <div className="flex shrink-0 flex-col">
      {renderField("to", "To")}
      {isCcVisible ? renderField("cc", "Cc") : null}
      {isBccVisible ? renderField("bcc", "Bcc") : null}
    </div>
  );
};

export default EmailRecipientFields;
