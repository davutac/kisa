import AccountProviderIcon from "@/components/accounts/account-provider-icon";
import { useAccount } from "@/state/accounts";

/**
 * Names the account a conversation belongs to, where a list mixes accounts:
 * its provider's logo, as the sidebar shows it, beside its address. An
 * account no longer connected keeps a person icon.
 */
const AccountChip = ({ accountId }: { readonly accountId: string }) => {
  const account = useAccount(accountId);

  return (
    <span
      className="text-muted-foreground ml-auto inline-flex max-w-[35%] min-w-0 shrink-0 items-center gap-1 text-[11px]"
      title={accountId}
    >
      <AccountProviderIcon
        className="size-3"
        provider={account?.provider ?? "imap"}
      />
      <bdi className="min-w-0 truncate">{accountId}</bdi>
    </span>
  );
};

export default AccountChip;
