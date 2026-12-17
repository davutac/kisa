import { parseFragment } from "parse5";
import type { DefaultTreeAdapterTypes } from "parse5";

// Keep both detection and the click-time read bounded. No mailbox-wide scan.
export const MAX_CODE_TEXT = 1600;
const MAX_CODE_HTML = 64 * 1024;
const MAX_MARKUP_TAGS = 600;
const SIX_DIGITS = /^\p{Nd}{6}$/u;
const NUMBER = /\p{Nd}{4,}/gu;

// "Sign in" is common in footers. In the body require a code phrase.
const SIGN_IN_SUBJECT =
  /(?<!\p{L})(?:sign[ -]?in|log[ -]?in|verify|verification|authentication|anmeldung|bestätigung|giriş)(?!\p{L})/iu;

const CODE_PHRASE =
  /\b(?:otp|passcode|one[ -]time password|(?:your|sign[ -]?in|log[ -]?in|one[ -]time|verification|authentication|security|confirmation|access)\s+code|bestätigungscode|anmeldecode|doğrulama kodu)\b|رمز (?:الدخول|التحقق)|認証|验证码|驗證碼/iu;

const CODE_LABEL = new RegExp(
  String.raw`(?:${CODE_PHRASE.source})(?:\s+is)?(?:\s*[:：-])?\s*$`,
  "iu"
);

/** Prefer a labeled code over unrelated numbers. Never choose between peers. */
const selectNumber = (text: string) => {
  let candidate: RegExpExecArray | undefined;
  let labeled: RegExpExecArray | undefined;
  let ambiguous = false;

  for (const match of text.matchAll(NUMBER)) {
    const [digits] = match;

    if (/^(?:19|20)\d{2}$/u.test(digits)) {
      continue;
    }

    const before = text.slice(0, match.index);
    const after = text.slice(match.index + digits.length);

    if (
      !SIX_DIGITS.test(digits) ||
      /(?:[\p{L}_/@=+-]|[#\p{Sc}]\s*|\d[.,:]|\d{3} |https?:\/\/\S*)$/u.test(
        before
      ) ||
      /^(?:[\p{L}_/@+-]|\s*[\p{Sc}%]|[.,:]\d| \d{3})/u.test(after)
    ) {
      ambiguous = true;
      continue;
    }

    if (CODE_LABEL.test(before)) {
      if (labeled && labeled[0] !== digits) {
        return;
      }

      labeled ??= match;
    }

    candidate ??= match;
    ambiguous ||= candidate[0] !== digits;
  }

  return labeled ?? (ambiguous ? undefined : candidate);
};

const hiddenOrQuoted = (element: DefaultTreeAdapterTypes.Element) =>
  /^(?:a|blockquote|del|head|script|style|template|noscript|title|svg|footer)$/u.test(
    element.tagName
  ) ||
  element.attrs.some(
    ({ name, value }) =>
      name === "hidden" ||
      (name === "aria-hidden" && value === "true") ||
      ((name === "id" || name === "class") &&
        /gmail_quote|yahoo_quoted|protonmail_quote|divRplyFwdMsg|moz-cite/iu.test(
          value
        )) ||
      (name === "style" &&
        /display\s*:\s*none|visibility\s*:\s*hidden|(?:opacity|font-size|max-height)\s*:\s*0(?:px)?(?:\s|;|!|$)/iu.test(
          value
        ))
  );

// The search rendition includes hidden and quoted text. Confirm both the
// keyword and the number against visible text without executing any markup.
const visibleText = (html: string) => {
  if ((html.match(/</gu)?.length ?? 0) > MAX_MARKUP_TAGS) {
    return "";
  }

  const parts: string[] = [];

  const visit = (node: DefaultTreeAdapterTypes.ParentNode, depth: number) => {
    if (depth > 48) {
      return;
    }

    for (const child of node.childNodes) {
      if ("value" in child) {
        parts.push(child.value);
      } else if ("tagName" in child && !hiddenOrQuoted(child)) {
        visit(child, depth + 1);
      }
    }
  };

  visit(parseFragment(html), 0);

  return parts.join(" ").replaceAll(/\s+/gu, " ").trim();
};

export const hasCodeHint = (subject: string, text: string) =>
  SIGN_IN_SUBJECT.test(subject) ||
  CODE_PHRASE.test(subject) ||
  CODE_PHRASE.test(text);

const candidateIn = (subject: string, text: string) => {
  if (text.length > MAX_CODE_TEXT || !hasCodeHint(subject, text)) {
    return;
  }

  const match = selectNumber(text);

  if (
    !match ||
    (/\p{Nd}{4}/u.test(subject) && selectNumber(subject)?.[0] !== match[0])
  ) {
    return;
  }

  return match;
};

/** The offset points into the same plain rendition used for local search. */
export const findBodyCode = (subject: string, text: string, html?: string) => {
  if (
    text.length > MAX_CODE_TEXT ||
    subject.length > 256 ||
    (html?.length ?? 0) > MAX_CODE_HTML ||
    !/\p{Nd}{6}/u.test(text)
  ) {
    return;
  }

  const match = candidateIn(subject, text);

  if (!match) {
    return;
  }

  if (html === undefined) {
    return /^\s*>|^-{3,}/mu.test(text) ? undefined : match.index;
  }

  return candidateIn(subject, visibleText(html))?.[0] === match[0]
    ? match.index
    : undefined;
};

export const readBodyCode = (text: string, offset: number) => {
  const match = selectNumber(text);

  return match?.index === offset ? match[0] : undefined;
};
