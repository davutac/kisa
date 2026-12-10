import { useCallback, useEffect, useMemo, useRef } from "react";

import { cn } from "@/lib/utils";
import { adaptToDarkSurface } from "@/mail/email-dark-surface";
import { neutralizeActiveElements } from "@/mail/email-frame";

const SIGNATURE_PREVIEW_CSP = [
  "default-src 'none'",
  "font-src data:",
  "form-action 'none'",
  "img-src data:",
  "style-src 'unsafe-inline'",
].join("; ");

const createSignaturePreviewDocument = (
  html: string,
  surface: "dark" | "light"
): string => `<!doctype html>
<html>
  <head>
    <meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="${SIGNATURE_PREVIEW_CSP}">
    <meta name="referrer" content="no-referrer">
    <meta name="color-scheme" content="${surface}">
    <style>
      :root { color-scheme: ${surface}; }
      html, body {
        height: auto !important;
        min-height: 0 !important;
        margin: 0;
        padding: 0;
        overflow: hidden !important;
        background: transparent;
        color: CanvasText;
        font: 14px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif;
      }
      body [data-kisa-signature="true"] {
        margin-top: 0 !important;
      }
      p { margin: 0; }
      p + p { margin-top: 0.5rem; }
      a { pointer-events: none; cursor: default; }
      img { max-width: 100%; }
      img[src^="cid:" i] { visibility: hidden; }
    </style>
  </head>
  <body>${neutralizeActiveElements(html)}</body>
</html>`;

interface SignaturePreviewFrameProps {
  readonly className?: string;
  readonly html: string;
  readonly surface: "dark" | "light";
  readonly title?: string;
  /**
   * Grows past a narrow parent to the width of content that cannot wrap, so
   * a parent that scrolls sideways shows all of it. Without this the
   * document crops what doesn't fit.
   */
  readonly widenToContent?: boolean;
}

const SignaturePreviewFrame = ({
  className,
  html,
  surface,
  title = "Email signature preview",
  widenToContent = false,
}: SignaturePreviewFrameProps) => {
  const frameRef = useRef<HTMLIFrameElement | null>(null);
  const observerRef = useRef<ResizeObserver | null>(null);

  const srcDoc = useMemo(
    () => createSignaturePreviewDocument(html, surface),
    [html, surface]
  );

  const measure = useCallback((frame: HTMLIFrameElement): void => {
    const doc = frame.contentDocument;

    if (doc === null) {
      return;
    }

    frame.style.height = "0px";

    const height = Math.max(
      doc.documentElement.scrollHeight,
      doc.body.scrollHeight,
      doc.body.offsetHeight
    );

    frame.style.height = `${Math.max(Math.ceil(height), 20)}px`;
  }, []);

  const handleLoad = useCallback(
    (frame: HTMLIFrameElement): void => {
      const doc = frame.contentDocument;

      if (doc === null) {
        return;
      }

      if (surface === "dark") {
        adaptToDarkSurface(doc, "dark");
      }

      // Measured once per document, outside the resize observer: widening the
      // frame resizes the document the observer watches.
      if (widenToContent) {
        frame.style.minWidth = "";

        const contentWidth = Math.max(
          doc.documentElement.scrollWidth,
          doc.body.scrollWidth
        );

        if (contentWidth > frame.clientWidth + 1) {
          frame.style.minWidth = `${contentWidth}px`;
        }
      }

      measure(frame);
      observerRef.current?.disconnect();

      const observer = new ResizeObserver(() => {
        measure(frame);
      });

      observer.observe(doc.documentElement);
      observer.observe(doc.body);
      observerRef.current = observer;
    },
    [measure, surface, widenToContent]
  );

  useEffect(
    () => () => {
      observerRef.current?.disconnect();
      observerRef.current = null;
    },
    []
  );

  return (
    <iframe
      className={cn("block w-full border-0 bg-transparent", className)}
      onLoad={(event) => handleLoad(event.currentTarget)}
      ref={frameRef}
      referrerPolicy="no-referrer"
      sandbox="allow-same-origin"
      srcDoc={srcDoc}
      tabIndex={-1}
      title={title}
    />
  );
};

export default SignaturePreviewFrame;
