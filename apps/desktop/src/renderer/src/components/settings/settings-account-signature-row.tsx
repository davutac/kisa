import { useMemo } from "react";

import {
  SettingsRowActions,
  SettingsRowContent,
  SettingsRowDescription,
  SettingsRowTitle,
} from "@/components/ui/settings";
import { toast } from "@/components/ui/toast";
import type { SettingsApi } from "@/platform/desktop";
import {
  describeEmailSignature,
  EMPTY_EMAIL_SIGNATURE,
  isEmailSignatureEmpty,
} from "@/shared/email-signature";
import type { EmailSignature } from "@/shared/email-signature";
import type { Account } from "@/shared/ipc/accounts";
import type { SignatureImageSource } from "@/shared/ipc/settings";
import {
  useAccountSettings,
  useAllAccountSettings,
} from "@/state/account-settings";
import { useAccounts } from "@/state/accounts";

import EmailSignatureDialog from "./email-signature-dialog";
import type { CopySignatureOption } from "./email-signature-dialog";
import { toAccountSettingsPage } from "./settings-pages";
import { toSettingsTarget } from "./settings-search";
import { SearchableSettingsRow } from "./settings-search-target";

interface SettingsAccountSignatureRowProps {
  account: Account;
  settingsApi: SettingsApi;
}

const SettingsAccountSignatureRow = ({
  account,
  settingsApi,
}: SettingsAccountSignatureRowProps) => {
  const { emailSignature } = useAccountSettings(account.email);
  const accounts = useAccounts();
  const allSettings = useAllAccountSettings();

  const copyOptions = useMemo<readonly CopySignatureOption[]>(
    () =>
      accounts.flatMap((otherAccount) => {
        if (otherAccount.email === account.email) {
          return [];
        }

        const otherSignature =
          allSettings.find(({ accountId }) => accountId === otherAccount.email)
            ?.emailSignature ?? EMPTY_EMAIL_SIGNATURE;

        return isEmailSignatureEmpty(otherSignature)
          ? []
          : [{ account: otherAccount, signature: otherSignature }];
      }),
    [account.email, accounts, allSettings]
  );

  const save = async (
    signature: EmailSignature,
    signatureImageSource?: SignatureImageSource
  ): Promise<boolean> => {
    try {
      const request =
        signatureImageSource === undefined
          ? { accountId: account.email, emailSignature: signature }
          : {
              accountId: account.email,
              emailSignature: signature,
              signatureImageSource,
            };

      const reply = await settingsApi.updateAccountSettings(request);

      if (!reply.ok) {
        toast.error(reply.error);

        return false;
      }

      toast.success("Signature saved");

      return true;
    } catch {
      toast.error("Could not save the signature", {
        description: "Please try again.",
      });

      return false;
    }
  };

  const summary = describeEmailSignature(emailSignature);

  return (
    <SearchableSettingsRow
      target={toSettingsTarget(
        toAccountSettingsPage(account.email),
        "signature"
      )}
    >
      <SettingsRowContent>
        <SettingsRowTitle>Email signature</SettingsRowTitle>
        <SettingsRowDescription>
          {isEmailSignatureEmpty(emailSignature)
            ? "Add an image, role, and links to outgoing mail from this account."
            : summary}
        </SettingsRowDescription>
      </SettingsRowContent>
      <SettingsRowActions>
        <EmailSignatureDialog
          account={account}
          copyOptions={copyOptions}
          onSave={save}
          settingsApi={settingsApi}
          triggerLabel={`Edit email signature for ${account.email}`}
          value={emailSignature}
        />
      </SettingsRowActions>
    </SearchableSettingsRow>
  );
};

export default SettingsAccountSignatureRow;
