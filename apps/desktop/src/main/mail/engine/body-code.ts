import { parseFragment } from "parse5";
import type { DefaultTreeAdapterTypes } from "parse5";

// Keep both detection and the click-time read bounded. No mailbox-wide scan.
export const MAX_CODE_TEXT = 1600;
const MAX_CODE_HTML = 64 * 1024;
const MAX_MARKUP_TAGS = 600;
const SIX_DIGITS = /^\p{Nd}{6}$/u;
const NUMBER = /\p{Nd}{4,}/gu;

/** A second plausible code, an identifier, a price or a URL rules out a guess. */
const uniqueNumber = (text: string) => {
  let candidate: RegExpExecArray | undefined;

  for (const match of text.matchAll(NUMBER)) {
    const [digits] = match;

    if (/^(?:19|20)\d{2}$/u.test(digits)) {
      continue;
    }

    const before = text.slice(0, match.index);
    const after = text.slice(match.index + digits.length);

    if (
      !SIX_DIGITS.test(digits) ||
      (candidate !== undefined && candidate[0] !== digits) ||
      /(?:[\p{L}_/@=+-]|[#\p{Sc}]\s*|\d[.,:]|\d{3} |https?:\/\/\S*)$/u.test(
        before
      ) ||
      /^(?:[\p{L}_/@+-]|\s*[\p{Sc}%]|[.,:]\d| \d{3})/u.test(after)
    ) {
      return;
    }

    candidate ??= match;
  }

  return candidate;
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

const prominent = (element: DefaultTreeAdapterTypes.Element) =>
  /^(?:h[1-6]|strong|b|code|pre)$/u.test(element.tagName) ||
  element.attrs.some(
    ({ name, value }) =>
      name === "style" &&
      /(?:font-size\s*:\s*(?:[2-9]\dpx|[2-9](?:rem|em))|letter-spacing\s*:\s*[1-9]|font-weight\s*:\s*(?:bold|[7-9]00))/iu.test(
        value
      )
  );

// Only inspect text nodes. Parsing never runs scripts or loads remote content.
const visibleCode = (html: string, digits: string, inSubject: boolean) => {
  // Bound parser work even if a small message is made entirely of nested tags.
  if ((html.match(/</gu)?.length ?? 0) > MAX_MARKUP_TAGS) {
    return false;
  }

  const visit = (
    node: DefaultTreeAdapterTypes.ParentNode,
    depth: number,
    highlighted: boolean
  ): boolean => {
    if (depth > 48) {
      return false;
    }

    // A numeric span inside a sentence is not an isolated paragraph.
    const parts = node.childNodes.filter((part) =>
      "value" in part ? part.value.trim() !== "" : "tagName" in part
    );

    const isolated =
      parts.length === 1 &&
      (highlighted || ("tagName" in node && /^(?:p|div)$/u.test(node.tagName)));

    return parts.some((child, index) => {
      if ("tagName" in child) {
        return (
          !hiddenOrQuoted(child) &&
          visit(child, depth + 1, isolated || prominent(child))
        );
      }

      if (!("value" in child)) {
        return false;
      }

      if (inSubject) {
        return child.value.includes(digits);
      }

      const ownLine =
        parts.length > 1 &&
        (index === 0 || parts[index - 1]?.nodeName === "br") &&
        (index === parts.length - 1 || parts[index + 1]?.nodeName === "br");

      return (isolated || ownLine) && child.value.trim() === digits;
    });
  };

  return visit(parseFragment(html), 0, false);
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

  const match = uniqueNumber(text);

  if (!match) {
    return;
  }

  const [digits] = match;
  const inSubject = uniqueNumber(subject)?.[0] === digits;

  if (!inSubject && /\p{Nd}{4}/u.test(subject)) {
    return;
  }

  if (html !== undefined) {
    return visibleCode(html, digits, inSubject) ? match.index : undefined;
  }

  if (/^\s*>|^-{3,}/mu.test(text)) {
    return;
  }

  return inSubject ||
    text.split(/\r?\n/u).some((line) => line.trim() === digits)
    ? match.index
    : undefined;
};

export const readBodyCode = (text: string, offset: number) => {
  const match = uniqueNumber(text);

  return match?.index === offset ? match[0] : undefined;
};
