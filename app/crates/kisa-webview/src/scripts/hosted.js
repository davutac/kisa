// For the systems where Rune hears the keyboard, the wheel and the pointer first
// and passes on what a message needs. Runs in Kisa's own world, before setup.js.
(() => {
  const getter = (prototype, name) =>
    Object.getOwnPropertyDescriptor(prototype, name).get;
  const readBody = getter(Document.prototype, "body");
  const readActive = getter(Document.prototype, "activeElement");
  const readParent = getter(Node.prototype, "parentElement");
  const box = (name) => getter(Element.prototype, name);
  const readScrollHeight = box("scrollHeight");
  const readScrollWidth = box("scrollWidth");
  const readClientHeight = box("clientHeight");
  const readClientWidth = box("clientWidth");
  const readScrollTop = box("scrollTop");
  const readScrollLeft = box("scrollLeft");
  const { closest, getClientRects, scrollBy } = Element.prototype;
  const { caretRangeFromPoint, createElement, createRange, elementFromPoint } =
    Document.prototype;
  const { querySelectorAll } = Document.prototype;
  const { click, focus } = HTMLElement.prototype;
  const LINK = "a[*|href], area[*|href], math[*|href], math [*|href]";
  const STOPS = `${LINK}, input, button, select, textarea, summary, [tabindex]`;

  const isOver = (rect, x, y) =>
    x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;

  const isOverText = (x, y) => {
    const node = caretRangeFromPoint.call(document, x, y)?.startContainer;

    if (!(node instanceof Text)) {
      return false;
    }

    const words = createRange.call(document);
    words.selectNodeContents(node);

    return [...words.getClientRects()].some((rect) => isOver(rect, x, y));
  };

  const cursorOver = (target, x, y) => {
    if (!(target instanceof Element)) {
      return "arrow";
    }

    const { cursor } = getComputedStyle(target);

    if (cursor === "pointer" || cursor === "text") {
      return cursor === "text" ? "text" : "link";
    }

    if (cursor !== "auto") {
      return "arrow";
    }

    if (closest.call(target, LINK) !== null) {
      return "link";
    }

    return isOverText(x, y) ? "text" : "arrow";
  };

  let lastCursor = "arrow";
  let lastMove = null;

  window.addEventListener(
    "mousemove",
    (event) => {
      const isWaiting = lastMove !== null;
      lastMove = event;

      if (isWaiting) {
        return;
      }

      requestAnimationFrame(() => {
        const { clientX, clientY, target } = lastMove;
        lastMove = null;
        const cursor = cursorOver(target, clientX, clientY);

        if (cursor !== lastCursor) {
          lastCursor = cursor;
          window.webkit.messageHandlers.kisa.postMessage(["cursor", cursor]);
        }
      });
    },
    { capture: true, passive: true }
  );

  // Scrolls the innermost thing under the point that can go that way.
  globalThis.kisaScroll = (x, y, left, top) => {
    const page = readBody.call(document);
    const sideways = Math.abs(left) > Math.abs(top);

    for (
      let element = elementFromPoint.call(document, x, y) ?? page, depth = 0;
      element && depth < 256;
      element = readParent.call(element), depth += 1
    ) {
      const style = getComputedStyle(element);
      const how = sideways ? style.overflowX : style.overflowY;
      const by = sideways ? left : top;
      const at = (sideways ? readScrollLeft : readScrollTop).call(element);
      const most = sideways
        ? readScrollWidth.call(element) - readClientWidth.call(element)
        : readScrollHeight.call(element) - readClientHeight.call(element);

      if (
        (how === "auto" || how === "scroll") &&
        (sideways || element !== page) &&
        (by < 0 ? at > 0 : at < most - 1)
      ) {
        scrollBy.call(element, {
          behavior: "instant",
          left: sideways ? left : 0,
          top: sideways ? 0 : top,
        });

        return;
      }
    }
  };

  // Gives the keyboard to the next link or control. After the last one it starts
  // over, as a message on its own does.
  globalThis.kisaStep = (backward) => {
    const stops = [...querySelectorAll.call(document, STOPS)].filter(
      (element) =>
        element.tabIndex >= 0 &&
        !element.disabled &&
        getClientRects.call(element).length > 0
    );
    const at = stops.indexOf(readActive.call(document));
    const next = backward
      ? stops.at(at < 0 ? -1 : at - 1)
      : stops[(at + 1) % stops.length];

    if (next !== undefined) {
      focus.call(next, { focusVisible: true, preventScroll: true });
    }
  };

  globalThis.kisaPress = () => {
    const element = readActive.call(document);

    if (element instanceof HTMLElement) {
      click.call(element);
    }
  };

  globalThis.kisaExtend = (direction, by) =>
    window.getSelection()?.modify("extend", direction, by);

  globalThis.kisaSelectAll = () => {
    const page = readBody.call(document);

    if (page !== null) {
      window.getSelection()?.selectAllChildren(page);
    }
  };

  // The selected words and, for programs that take it, how they look.
  globalThis.kisaSelected = () => {
    const selection = window.getSelection();

    if (selection === null || selection.isCollapsed) {
      return null;
    }

    const holder = createElement.call(document, "div");
    holder.append(selection.getRangeAt(0).cloneContents());

    return JSON.stringify([selection.toString(), holder.innerHTML]);
  };
})();
