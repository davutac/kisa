import { rankAddressMatches, toAddressQuery } from "@/shared/address-match";

// A local part only starts where a run of local-part characters starts. Every
// later position in the same run reaches the same `@`, so trying them all would
// rescan a long run once per character on the renderer thread.
const EMAIL_ADDRESS_PATTERN =
  /(?<![\w.!#$%&'*+/=?^`{|}~-])[\w.!#$%&'*+/=?^`{|}~-]+@[\dA-Za-z](?:[\dA-Za-z-]{0,61}[\dA-Za-z])?(?:\.[\dA-Za-z](?:[\dA-Za-z-]{0,61}[\dA-Za-z])?)*/gu;

export const extractEmailAddresses = (header?: string): readonly string[] =>
  header?.match(EMAIL_ADDRESS_PATTERN) ?? [];

export const parseEmailAddressList = (value: string): readonly string[] => {
  const tokens = value
    .split(/[,;\n]+/u)
    .map((token) => token.trim())
    .filter((token) => token.length > 0);

  // A delivery shortcut can commit the address and send in one press.
  // Never extract and silently send to a substring of a mistyped recipient.
  const addresses: string[] = [];

  for (const token of tokens) {
    const [address, extra] = extractEmailAddresses(token);

    if (
      !address ||
      extra ||
      !(token === address || token.endsWith(`<${address}>`))
    ) {
      return [];
    }

    addresses.push(address);
  }

  return addresses;
};

export const mergeUniqueEmailAddresses = (
  current: readonly string[],
  additions: readonly string[]
): readonly string[] => {
  const seen = new Set(current.map((address) => address.toLowerCase()));

  const uniqueAdditions = additions.filter((address) => {
    const normalizedAddress = address.toLowerCase();

    if (seen.has(normalizedAddress)) {
      return false;
    }

    seen.add(normalizedAddress);

    return true;
  });

  return [...current, ...uniqueAdditions];
};

interface ThreadAddressHeaders {
  bcc?: string;
  cc?: string;
  from: string;
  replyTo?: string;
  to?: string;
}

/** Participants from the newest messages are the most likely reply targets. */
export const getThreadEmailAddresses = (
  messages: readonly ThreadAddressHeaders[],
  excluded: readonly string[] = []
): readonly string[] => {
  const excludedAddresses = new Set(
    excluded.map((address) => address.toLowerCase())
  );

  const newestFirst = messages.toReversed();

  const addresses = newestFirst.flatMap((message) =>
    [
      message.replyTo,
      message.from,
      message.to,
      message.cc,
      message.bcc,
    ].flatMap((header) => extractEmailAddresses(header))
  );

  return mergeUniqueEmailAddresses([], addresses).filter(
    (address) => !excludedAddresses.has(address.toLowerCase())
  );
};

export interface EmailAddressSuggestion {
  address: string;
  name?: string;
}

// Ranked as main ranks correspondents, so the conversation's own addresses
// and indexed ones interleave by how well they match; an exact one comes
// first, and within a tier the given order holds.
export const findEmailAddressSuggestions = (
  draft: string,
  candidates: readonly EmailAddressSuggestion[],
  excluded: readonly string[] = [],
  limit = 8
): readonly EmailAddressSuggestion[] => {
  if (draft.length === 0 || draft.trim() !== draft) {
    return [];
  }

  const seen = new Set(excluded.map((address) => address.toLowerCase()));

  const unique = candidates.filter(({ address }) => {
    const normalizedAddress = address.toLowerCase();

    if (seen.has(normalizedAddress)) {
      return false;
    }

    seen.add(normalizedAddress);

    return true;
  });

  return rankAddressMatches(toAddressQuery(draft), unique).slice(0, limit);
};

export interface MailboxAddress {
  email: string;
  name?: string;
}

export const parseMailboxAddress = (header: string): MailboxAddress => {
  const [email] = extractEmailAddresses(header);

  if (email === undefined) {
    return { email: header };
  }

  const angleBracketIndex = header.indexOf("<");

  const rawName =
    angleBracketIndex === -1 ? "" : header.slice(0, angleBracketIndex).trim();

  const name = rawName.replaceAll(/^"|"$/gu, "").trim();

  return name.length === 0 ? { email } : { email, name };
};
