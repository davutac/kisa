// Puts inline images that arrived after the message was shown where the
// message points at them, by the same rule as `fill_inline_images`.

const CID_URL_PATTERN = /cid:(?<id>[^"'\s)>]+)/giu;

const CID_ATTRIBUTES = [
  "background",
  "href",
  "poster",
  "src",
  "srcset",
  "style",
];

const CID_ELEMENT_SELECTOR = CID_ATTRIBUTES.map(
  (name) => `[${name}*="cid:" i]:not(a, area)`
).join(",");

const normalizeContentId = (contentId) => {
  const trimmed = contentId.trim().replaceAll(/^<|>$/gu, "");

  try {
    return decodeURIComponent(trimmed).toLowerCase();
  } catch {
    return trimmed.toLowerCase();
  }
};

const fillInlineImages = (images) => {
  const fill = (text) =>
    text.replaceAll(
      CID_URL_PATTERN,
      (reference, contentId) =>
        images.get(normalizeContentId(contentId)) ?? reference
    );

  for (const element of selectAll(CID_ELEMENT_SELECTOR)) {
    for (const name of CID_ATTRIBUTES) {
      const value = Element.prototype.getAttribute.call(element, name);
      const filled = value === null ? null : fill(value);

      if (filled !== value) {
        Element.prototype.setAttribute.call(element, name, filled);
      }
    }
  }

  for (const style of selectAll("style")) {
    const filled = fill(style.textContent);

    if (filled !== style.textContent) {
      style.textContent = filled;
    }
  }
};
