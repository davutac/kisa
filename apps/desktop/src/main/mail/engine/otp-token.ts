import {
  getHeaderValues,
  isOtpHeader,
  OTP_TOKEN_HEADER,
} from "@repo/mail/headers";
import type { MessageHeader } from "@repo/mail/headers";
import { Option, Predicate, Schema } from "effect";
import { parseItem } from "structured-headers";

// Bound what a sender can put on the clipboard, even after a deliberate click.
const isCode = Schema.is(
  Schema.String.check(
    Schema.isMaxLength(64),
    Schema.isPattern(/^[A-Za-z0-9]+(?:[ _-][A-Za-z0-9]+)*$/u)
  )
);

// Structured field errors may contain the code.
const parseToken = Option.liftThrowable(parseItem);

export const readOtpToken = (
  headers: readonly MessageHeader[]
): string | undefined => {
  const values = getHeaderValues(headers, OTP_TOKEN_HEADER);
  const [value] = values;

  if (values.length !== 1 || value === undefined || value.length > 4096) {
    return;
  }

  const item = parseToken(value);

  if (Option.isNone(item)) {
    return;
  }

  const [code, parameters] = item.value;
  const origin = parameters.get("origin");

  return isCode(code) &&
    Predicate.isString(origin) &&
    origin.startsWith("https://") &&
    URL.parse(origin)?.origin === origin
    ? code
    : undefined;
};

/** The thread projection relies on every stored OTP field being valid. */
export const validateOtpHeaders = (headers: readonly MessageHeader[]) => {
  if (!headers.some(isOtpHeader) || readOtpToken(headers) !== undefined) {
    return headers;
  }

  return headers.filter((header) => !isOtpHeader(header));
};
