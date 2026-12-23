// Runs in Kisa's own content world, before any script a document brings. The
// message cannot see these functions or the handler they report to.
//
// A message can still shadow names on `document` and on its form elements
// (`<img name="body">`), so every property is read through its prototype.
(() => {
  const getter = (prototype, name) =>
    Object.getOwnPropertyDescriptor(prototype, name).get;
  const readBody = getter(Document.prototype, "body");
  const readRoot = getter(Document.prototype, "documentElement");
  const readActive = getter(Document.prototype, "activeElement");
  const readStyle = getter(HTMLElement.prototype, "style");
  const readParent = getter(Node.prototype, "parentElement");
  const readBase = getter(Node.prototype, "baseURI");
  const readText = getter(Node.prototype, "textContent");
  const writeText = Object.getOwnPropertyDescriptor(
    Node.prototype,
    "textContent"
  ).set;
  const box = (name) => getter(Element.prototype, name);
  const readScrollHeight = box("scrollHeight");
  const readScrollWidth = box("scrollWidth");
  const readClientHeight = box("clientHeight");
  const readClientWidth = box("clientWidth");
  const readScrollTop = box("scrollTop");
  const readScrollLeft = box("scrollLeft");
  const readOffsetHeight = getter(HTMLElement.prototype, "offsetHeight");
  const { getAttribute, getBoundingClientRect, matches, setAttribute } =
    Element.prototype;
  const { elementFromPoint, querySelectorAll } = Document.prototype;
  const setProperty = CSSStyleDeclaration.prototype.setProperty;
  const post = (...message) =>
    window.webkit.messageHandlers.kisa.postMessage(message);

  const root = () => readRoot.call(document);

  const body = () => {
    const element = readBody.call(document);

    return element instanceof HTMLBodyElement ? element : null;
  };

  // The view is made as tall as the message, so a length measured in viewport
  // heights would grow with every measurement. Such lengths are taken from a
  // 600px window instead, and a least height asks for nothing.
  const fixViewportUnits = (css) =>
    css
      .replace(/(min-height\s*:\s*)[\d.]+(?:[sld]?vh|[sld]?vb)/giu, "$10px")
      .replace(
        /(^|[\s:,(+*/-])(\d{1,6}(?:\.\d{0,6})?|\.\d{1,6})(?:[sld]?vh|[sld]?vb)\b/giu,
        (_match, before, value) => `${before}${Number(value) * 6}px`
      );

  for (const sheet of querySelectorAll.call(document, "style")) {
    const css = readText.call(sheet);

    if (/\d[sld]?v[hb]\b/iu.test(css)) {
      writeText.call(sheet, fixViewportUnits(css));
    }
  }

  for (const element of querySelectorAll.call(
    document,
    '[style*="vh" i], [style*="vb" i]'
  )) {
    const css = getAttribute.call(element, "style") ?? "";
    setAttribute.call(element, "style", fixViewportUnits(css));
  }

  const force = (element, rules) => {
    const style = readStyle.call(element);

    for (const [name, value] of rules) {
      setProperty.call(style, name, value, "important");
    }
  };

  const naturalHeight = [
    ["height", "auto"],
    ["max-height", "none"],
    ["min-height", "0"],
  ];

  if (body() !== null) {
    force(root(), [...naturalHeight, ["overflow", "hidden"]]);
    // The body scrolls sideways when the message is wider than its view, and
    // holds absolutely placed content, so that its height counts.
    force(body(), [
      ...naturalHeight,
      ["overflow-x", "auto"],
      ["overflow-y", "hidden"],
      ["position", "relative"],
    ]);
  }

  // Heights come from element boxes. The root's scroll height is never below
  // the view's own height, so a message could grow by it but never shrink.
  let lastHeight = -1;
  let lastWidth = -1;

  const measure = () => {
    const element = body();

    if (element === null) {
      return;
    }

    const page = getBoundingClientRect.call(root());
    const content = getBoundingClientRect.call(element);
    const edges = content.height - readClientHeight.call(element);
    const height = Math.max(
      page.height,
      readOffsetHeight.call(element),
      content.top - page.top + readScrollHeight.call(element) + edges
    );
    const width = window.innerWidth;

    if (height !== lastHeight || width !== lastWidth) {
      lastHeight = height;
      lastWidth = width;
      post("height", height, width);
    }
  };

  // Which ways a wheel gesture at a point would scroll something inside the
  // message. The page itself never scrolls up or down.
  const SCROLLS = new Set(["auto", "scroll"]);
  let lastReach = "";

  const reach = (from) => {
    let [left, right, up, down] = [false, false, false, false];
    const page = body();

    for (
      let element = from, depth = 0;
      element && depth < 256;
      element = readParent.call(element), depth += 1
    ) {
      const x = readScrollWidth.call(element) - readClientWidth.call(element);
      const y = readScrollHeight.call(element) - readClientHeight.call(element);

      if (x > 1 || y > 1) {
        const style = getComputedStyle(element);

        if (x > 1 && SCROLLS.has(style.overflowX)) {
          const at = readScrollLeft.call(element);
          left ||= at > 0;
          right ||= at < x - 1;
        }

        if (y > 1 && element !== page && SCROLLS.has(style.overflowY)) {
          const at = readScrollTop.call(element);
          up ||= at > 0;
          down ||= at < y - 1;
        }
      }
    }

    const next = [left, right, up, down].map(Number).join("");

    if (next !== lastReach) {
      lastReach = next;
      post("reach", left, right, up, down);
    }
  };

  let hovered = null;

  // Called by the view when a gesture may start without the pointer having
  // moved inside the message.
  globalThis.kisaProbe = (x, y) => {
    hovered = elementFromPoint.call(document, x, y);
    reach(hovered ?? body());
  };

  // Everything in a formula can be a link.
  const LINK = "a[*|href], area[*|href], math[*|href], math [*|href]";
  const readDrawn = getter(SVGAElement.prototype, "href");

  // Where a link in a drawing leads now. The drawing can give it another address
  // over time, which its attribute does not tell.
  const drawnAddress = (link) =>
    link instanceof SVGAElement ? readDrawn.call(link).animVal : undefined;

  const isLink = (element) =>
    matches.call(element, LINK) || Boolean(drawnAddress(element));

  // Kisa's shortcuts work while text or a link has the focus. A control the
  // sender placed, or editable text, keeps every key.
  let lastFocus = "text";

  const reportFocus = () => {
    const element = readActive.call(document);
    let focus = "control";

    if (element === null || element === body() || element === root()) {
      focus = "text";
    } else if (isLink(element)) {
      focus = "link";
    }

    if (
      element !== null &&
      matches.call(element, "[contenteditable], [contenteditable] *")
    ) {
      focus = "control";
    }

    if (focus !== lastFocus) {
      lastFocus = focus;
      post("focus", focus);
    }
  };

  let lastSelected = false;

  const reportSelection = () => {
    const selection = window.getSelection();
    const selected = selection !== null && !selection.isCollapsed;

    if (selected !== lastSelected) {
      lastSelected = selected;
      post("selection", selected);
    }
  };

  const listen = (type, listener) =>
    window.addEventListener(type, listener, { capture: true, passive: true });

  // WebKit connects to a pressed link's server before it asks whether it may go
  // there, so presses end here. The view's own policy stays as the second lock.
  const addressOf = (link) => {
    for (const type of [HTMLAnchorElement, HTMLAreaElement]) {
      if (link instanceof type) {
        return getter(type.prototype, "href").call(link);
      }
    }

    const address =
      drawnAddress(link) ??
      getAttribute.call(link, "href") ??
      getAttribute.call(link, "xlink:href");

    return URL.parse(address, readBase.call(document))?.href ?? "";
  };

  const press = (event) => {
    const link = event
      .composedPath()
      .find((node) => node instanceof Element && isLink(node));

    if (link !== undefined && event.button < 2) {
      event.preventDefault();
      post("link", addressOf(link));
    }
  };

  for (const type of ["click", "auxclick"]) {
    window.addEventListener(type, press, { capture: true });
  }

  window.addEventListener("submit", (event) => event.preventDefault(), {
    capture: true,
  });

  listen("focusin", reportFocus);
  listen("focusout", () => queueMicrotask(reportFocus));
  listen("selectionchange", reportSelection);
  listen("mouseover", (event) => {
    if (event.target instanceof Element) {
      hovered = event.target;
      reach(hovered);
    }
  });
  listen("scroll", () => reach(hovered ?? body()));
  // An image that arrived may have moved content the observer does not watch.
  listen("load", measure);

  if (body() !== null) {
    const observer = new ResizeObserver(measure);
    observer.observe(root());
    observer.observe(body());
  }

  globalThis.kisaRun = (name, again, run) => {
    const attempt = () => {
      try {
        const value = run();
        post("script", name, value === undefined ? null : value);
      } catch {
        // The exception may quote the message, so only the name is reported.
        post("script-failed", name);
      }

      measure();
    };

    attempt();

    if (again) {
      window.addEventListener("load", attempt, { once: true });
    }
  };

  globalThis.kisaReady = () => {
    measure();
    reach(body());
    reportFocus();
    post("ready");
  };
})();
