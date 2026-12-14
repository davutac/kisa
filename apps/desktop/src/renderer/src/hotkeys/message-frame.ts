import { createStore } from "zustand/vanilla";

// Key events in an HTML email never bubble to the reader. Register with
// ui-sdk in just the focused document, even with many messages expanded.
const focused = createStore<Document | null>()(() => null);

export const connectMessageFrame = (frame: HTMLIFrameElement) => {
  const doc = frame.contentDocument;
  const view = doc?.defaultView;

  if (!doc || !view) {
    return;
  }

  const enter = () => {
    if (frame.contentDocument === doc && document.activeElement === frame) {
      focused.setState(doc, true);
    }
  };

  const leave = () => {
    if (focused.getState() === doc) {
      focused.setState(null, true);
    }
  };

  view.addEventListener("focus", enter);
  view.addEventListener("blur", leave);
  enter();

  return () => {
    view.removeEventListener("focus", enter);
    view.removeEventListener("blur", leave);
    leave();
  };
};

// Read-only message text and links may take reader shortcuts. Never take
// over a sender's form controls, editable content or a replaced document.
export const canUseMessageKeys = (doc: Document) => {
  const frame = document.activeElement;
  const active = doc.activeElement;

  return (
    frame instanceof HTMLIFrameElement &&
    frame.contentDocument === doc &&
    active !== null &&
    (active === doc.body ||
      active === doc.documentElement ||
      active.matches("a[href],area[href]")) &&
    !active.closest("[contenteditable]")
  );
};

export const watchFocusedMessage = (
  register: (doc: Document) => () => void
) => {
  let remove: (() => void) | undefined;

  const sync = (doc: Document | null) => {
    remove?.();
    remove = doc ? register(doc) : undefined;
  };

  sync(focused.getState());
  const unsubscribe = focused.subscribe(sync);

  return () => {
    unsubscribe();
    remove?.();
  };
};
