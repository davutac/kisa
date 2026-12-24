const HTML_NAMESPACE = "http://www.w3.org/1999/xhtml";
const XLINK_NAMESPACE = "http://www.w3.org/1999/xlink";
const EXTERNAL_LINK_PROTOCOLS = new Set(["http:", "https:"]);

const toExternalUrl = (href, baseUrl) => {
  try {
    const url = new URL(href, baseUrl);

    return EXTERNAL_LINK_PROTOCOLS.has(url.protocol) ? url.href : undefined;
  } catch {
    return undefined;
  }
};

/**
 * Sends every web link in a parsed message to a new window, which the app
 * opens in the system browser, and disarms every other link. The app checks
 * the address again before it opens one (`external_link`).
 */
const prepareEmailLinks = () => {
  const baseUrl = readFrom(Node.prototype, "baseURI", document);

  // A drawing can give its links an address after they were looked at here.
  for (const change of selectAll("animate, set")) {
    if (/^\s*(?:xlink:)?href\s*$/iu.test(change.getAttribute("attributeName"))) {
      change.remove();
    }
  }

  // Everything in a formula can be a link.
  for (const link of selectAll("a, area, math, math *")) {
    // A link in a drawing or a formula cannot be pointed at a new window, so it
    // loses its target.
    if (link.namespaceURI !== HTML_NAMESPACE) {
      link.removeAttribute("href");
      link.removeAttributeNS(XLINK_NAMESPACE, "href");
      continue;
    }

    const href = link.getAttribute("href");

    if (href === null) {
      continue;
    }

    const url = toExternalUrl(href, baseUrl);

    if (url === undefined) {
      link.removeAttribute("href");
      link.removeAttribute("target");
      continue;
    }

    // A link is for opening and nothing else: `ping` would report the click to
    // a second host, and `download` turns the click into a download.
    link.removeAttribute("download");
    link.removeAttribute("ping");
    link.setAttribute("href", url);
    link.setAttribute("referrerpolicy", "no-referrer");
    link.setAttribute("rel", "noopener noreferrer");
    link.setAttribute("target", "_blank");
  }
};
