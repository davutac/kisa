import { describe, expect, it } from "vitest";

import {
  composeMessage,
  forwardBody,
  replyBody,
} from "../src/main/mail/engine/outgoing-message";
import {
  computeSignatureImageDisplaySize,
  copyEmailSignatureForAccount,
  decodeStoredEmailSignature,
  EMPTY_EMAIL_SIGNATURE,
  isEmailSignatureEmpty,
  normalizeEmailSignature,
  normalizeSignatureUrl,
  shouldIncludeSignatureForDraftKind,
} from "../src/shared/email-signature";
import type {
  SignatureImage,
  StructuredEmailSignature,
} from "../src/shared/email-signature";
import {
  compileEmailSignature,
  createEmailSignatureSnapshot,
  stitchEmailSignature,
} from "../src/shared/email-signature-render";

const sampleImage: SignatureImage = {
  alt: "Davut",
  assetId: "asset-1",
  contentId: "asset-1@signature.kisa.email",
  frame: "circle",
  height: 56,
  href: "https://kisa.email",
  size: "md",
  width: 56,
};

const sampleStructured: StructuredEmailSignature = {
  accentColor: "#2563EB",
  company: "Kisa",
  companyUrl: "kisa.email",
  image: sampleImage,
  includeOnReplies: false,
  items: [
    {
      id: "item-1",
      kind: "email",
      label: "davut@kisa.email",
      value: "davut@kisa.email",
    },
    { id: "item-2", kind: "phone", label: "", value: "+49 30 5550100" },
    { id: "item-3", kind: "link", label: "GitHub", value: "github.com/kisa" },
    { id: "item-4", kind: "text", label: "", value: "Berlin · CET" },
  ],
  layout: "split",
  mode: "structured",
  name: "Davut Caliskan",
  note: "Minimal local-first mail",
  role: "Founder",
};

const scriptScheme = ["java", "script:"].join("");

const decodeBodyParts = (raw: Uint8Array) => {
  const mime = Buffer.from(raw).toString("utf-8");

  const decodePart = (contentType: string): string => {
    const marker = `Content-Type: ${contentType}; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n`;
    const start = mime.indexOf(marker);

    if (start === -1) {
      return "";
    }

    const rest = mime.slice(start + marker.length);
    const end = rest.indexOf("\r\n--");

    const encoded = (end === -1 ? rest : rest.slice(0, end)).replaceAll(
      "\r\n",
      ""
    );

    return Buffer.from(encoded, "base64").toString("utf-8");
  };

  return {
    html: decodePart("text/html"),
    mime,
    text: decodePart("text/plain"),
  };
};

describe("email signature model and compiler", () => {
  it("upgrades legacy stored `{ html, text }` signatures into freeform mode", () => {
    expect(
      decodeStoredEmailSignature({
        html: "<p>Best,<br>Ana</p>",
        text: "Best,\r\nAna",
      })
    ).toStrictEqual({
      html: "<p>Best,<br>Ana</p>",
      includeOnReplies: true,
      mode: "freeform",
      text: "Best,\nAna",
    });

    expect(decodeStoredEmailSignature({ html: "", text: "   " })).toStrictEqual(
      EMPTY_EMAIL_SIGNATURE
    );
  });

  it("rejects unsafe URL schemes", () => {
    expect({
      bare: normalizeSignatureUrl("kisa.email"),
      data: normalizeSignatureUrl("data:text/html,<script>"),
      file: normalizeSignatureUrl("file:///etc/passwd"),
      script: normalizeSignatureUrl(`${scriptScheme}alert(1)`),
    }).toStrictEqual({
      bare: "https://kisa.email/",
      data: undefined,
      file: undefined,
      script: undefined,
    });
  });

  it("escapes hostile HTML in structured fields and emits no background colors", () => {
    const compiled = compileEmailSignature({
      ...sampleStructured,
      company: '<img src=x onerror="alert(1)">',
      companyUrl: `${scriptScheme}alert(1)`,
      image: {
        ...sampleImage,
        alt: '" onload="alert(1)',
        href: `${scriptScheme}alert(2)`,
      },
      items: [
        {
          id: "bad-link",
          kind: "link",
          label: "<b>Click</b>",
          value: `${scriptScheme}alert(3)`,
        },
        {
          id: "good-link",
          kind: "link",
          label: "<Script>",
          value: "https://kisa.email/?a=1&b=2",
        },
      ],
      name: "<script>alert(1)</script>",
      note: "Line 1\n<b>Line 2</b>",
      role: "A & B",
    });

    expect({
      hasBackground: /background(?:-color)?\s*:/iu.test(compiled.html),
      hasRawImg: compiled.html.includes("<img src=x"),
      hasRawScript: compiled.html.includes("<script>"),
      hasScriptScheme: compiled.html.includes(scriptScheme),
    }).toStrictEqual({
      hasBackground: false,
      hasRawImg: false,
      hasRawScript: false,
      hasScriptScheme: false,
    });

    expect({
      companyEscaped: compiled.html.includes(
        "&lt;img src=x onerror=&quot;alert(1)&quot;&gt;"
      ),
      linkLabelEscaped: compiled.html.includes("&lt;Script&gt;"),
      nameEscaped: compiled.html.includes(
        "&lt;script&gt;alert(1)&lt;/script&gt;"
      ),
      noteEscaped: compiled.html.includes(
        "Line 1<br>&lt;b&gt;Line 2&lt;/b&gt;"
      ),
      roleEscaped: compiled.html.includes("A &amp; B"),
    }).toStrictEqual({
      companyEscaped: true,
      linkLabelEscaped: true,
      nameEscaped: true,
      noteEscaped: true,
      roleEscaped: true,
    });
  });

  it("compiles split, stacked, and minimal layouts with clean plain text", () => {
    const split = compileEmailSignature(sampleStructured);

    const stacked = compileEmailSignature({
      ...sampleStructured,
      layout: "stacked",
    });

    const minimal = compileEmailSignature({
      ...sampleStructured,
      layout: "minimal",
    });

    expect(split.text).toBe(
      "-- \nDavut Caliskan\nFounder · Kisa\ndavut@kisa.email · +49 30 5550100 · GitHub (https://github.com/kisa) · Berlin · CET\nMinimal local-first mail"
    );

    expect({
      minimalHidesImage: !minimal.html.includes("<img"),
      minimalTopBorder: minimal.html.includes("border-top:1px solid #2563eb;"),
      splitCid: split.html.includes('src="cid:asset-1@signature.kisa.email"'),
      splitDimensions: split.html.includes('width="56" height="56"'),
      splitDivider: split.html.includes("border-left:2px solid #2563eb;"),
      stackedCid: stacked.html.includes(
        'src="cid:asset-1@signature.kisa.email"'
      ),
      stackedNoLeftDivider: !stacked.html.includes("border-left:2px solid"),
    }).toStrictEqual({
      minimalHidesImage: true,
      minimalTopBorder: true,
      splitCid: true,
      splitDimensions: true,
      splitDivider: true,
      stackedCid: true,
      stackedNoLeftDivider: true,
    });

    expect(
      isEmailSignatureEmpty(
        normalizeEmailSignature({
          ...EMPTY_EMAIL_SIGNATURE,
          image: sampleImage,
          layout: "minimal",
        })
      )
    ).toBeTruthy();
  });

  it("copies a signature for another account and swaps its exact matching email item", () => {
    let counter = 0;

    const copied = copyEmailSignatureForAccount(
      sampleStructured,
      "davut@kisa.email",
      "davut@personal.example",
      () => {
        counter += 1;

        return `copied-${counter}`;
      }
    );

    expect(copied).toMatchObject({
      items: [
        {
          id: "copied-1",
          kind: "email",
          label: "davut@personal.example",
          value: "davut@personal.example",
        },
        { id: "copied-2", kind: "phone" },
        { id: "copied-3", kind: "link" },
        { id: "copied-4", kind: "text" },
      ],
      mode: "structured",
    });
  });

  it("computes deterministic avatar and logo display sizes", () => {
    expect({
      avatar: computeSignatureImageDisplaySize(400, 200, "circle", "sm"),
      logo: computeSignatureImageDisplaySize(400, 100, "logo", "md"),
    }).toStrictEqual({
      avatar: { height: 40, width: 40 },
      logo: { height: 44, width: 176 },
    });
  });

  it("respects includeOnReplies across draft kinds", () => {
    expect({
      forwardOff: shouldIncludeSignatureForDraftKind(
        sampleStructured,
        "forward"
      ),
      newOff: shouldIncludeSignatureForDraftKind(sampleStructured, "new"),
      replyAllOff: shouldIncludeSignatureForDraftKind(
        sampleStructured,
        "reply-all"
      ),
      replyOff: shouldIncludeSignatureForDraftKind(sampleStructured, "reply"),
      replyOn: shouldIncludeSignatureForDraftKind(
        { ...sampleStructured, includeOnReplies: true },
        "reply"
      ),
    }).toStrictEqual({
      forwardOff: false,
      newOff: true,
      replyAllOff: false,
      replyOff: false,
      replyOn: true,
    });
  });

  it("stitches signature before quoted reply and forward content with multipart/related cid image", () => {
    const snapshot = createEmailSignatureSnapshot(
      "davut@kisa.email",
      sampleStructured
    );

    const stitched = stitchEmailSignature(
      { html: "<p>Sounds good!</p>", text: "Sounds good!" },
      snapshot
    );

    const quoted = {
      body: { html: "<p>Original message</p>", text: "Original message" },
      from: "sender@example.com",
      sentAt: Date.UTC(2026, 10, 25, 10, 0),
      subject: "Plans",
    };

    const replied = replyBody(stitched, quoted);
    const forwarded = forwardBody(stitched, quoted);

    expect({
      forwardOrder:
        forwarded.html.indexOf("data-kisa-signature") <
        forwarded.html.indexOf("Forwarded message"),
      imageAssetId: snapshot?.imageAssetId,
      imageContentId: snapshot?.imageContentId,
      replyHtmlOrder:
        replied.html.indexOf("Sounds good!") <
          replied.html.indexOf("data-kisa-signature") &&
        replied.html.indexOf("data-kisa-signature") <
          replied.html.indexOf("gmail_quote"),
      replyTextOrder:
        replied.text.indexOf("Davut Caliskan") <
        replied.text.indexOf("> Original message"),
    }).toStrictEqual({
      forwardOrder: true,
      imageAssetId: "asset-1",
      imageContentId: "asset-1@signature.kisa.email",
      replyHtmlOrder: true,
      replyTextOrder: true,
    });

    const composed = composeMessage({
      attachments: [
        {
          bytes: new Uint8Array([137, 80, 78, 71]),
          contentId: snapshot?.imageContentId,
          filename: "avatar.png",
          mediaType: "image/png",
        },
        {
          bytes: new Uint8Array([1, 2, 3]),
          filename: "report.pdf",
          mediaType: "application/pdf",
        },
      ],
      bcc: [],
      body: replied,
      cc: [],
      date: new Date(Date.UTC(2026, 10, 25, 11, 0)),
      from: { address: "davut@kisa.email", name: "Davut" },
      messageId: "msg-1@kisa.email",
      subject: "Re: Plans",
      to: [{ address: "sender@example.com" }],
    });

    const decoded = decodeBodyParts(composed.transmitted);

    expect({
      hasCidHeader: decoded.mime.includes(
        "Content-ID: <asset-1@signature.kisa.email>"
      ),
      hasCidHtml: decoded.html.includes(
        'src="cid:asset-1@signature.kisa.email"'
      ),
      hasInlineDisposition: decoded.mime.includes(
        'Content-Disposition: inline;\r\n filename="avatar.png"'
      ),
      hasMixed: decoded.mime.includes("Content-Type: multipart/mixed;"),
      hasRegularAttachment: decoded.mime.includes(
        'Content-Disposition: attachment;\r\n filename="report.pdf"'
      ),
      hasRelated: decoded.mime.includes("Content-Type: multipart/related;"),
      hasTextSignature: decoded.text.includes("Davut Caliskan"),
    }).toStrictEqual({
      hasCidHeader: true,
      hasCidHtml: true,
      hasInlineDisposition: true,
      hasMixed: true,
      hasRegularAttachment: true,
      hasRelated: true,
      hasTextSignature: true,
    });
  });
});
