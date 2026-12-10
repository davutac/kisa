import type {
  EmailSignature,
  EmailSignatureBody,
  EmailSignatureSnapshot,
  SignatureImage,
  SignatureItem,
  StructuredEmailSignature,
} from "./email-signature";
import {
  isEmailSignatureEmpty,
  normalizeEmailSignature,
  normalizeSignatureUrl,
} from "./email-signature";

const FONT_STACK =
  "-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif";

const MUTED_TEXT_COLOR = "#6b7280";
const DEFAULT_DIVIDER_COLOR = "#d4d4d8";

const SEPARATOR_HTML =
  '<span style="color:#a1a1aa;padding:0 5px;">&middot;</span>';

const escapeHtml = (value: string): string =>
  value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");

const escapeMultilineHtml = (value: string): string =>
  escapeHtml(value).replaceAll("\n", "<br>");

const displayUrlLabel = (url: string): string => {
  try {
    const parsed = new URL(url);
    const host = parsed.hostname.replace(/^www\./iu, "");
    const pathname = parsed.pathname === "/" ? "" : parsed.pathname;

    return `${host}${pathname}`;
  } catch {
    return url;
  }
};

const toPhoneHref = (phone: string): string | undefined => {
  const digits = phone.replaceAll(/[^\d+]/gu, "");

  return digits.length >= 3 ? `tel:${digits}` : undefined;
};

const renderLinkStyle = (accentColor: string | undefined): string =>
  accentColor === undefined
    ? "text-decoration:none;white-space:nowrap;"
    : `color:${accentColor};text-decoration:none;white-space:nowrap;`;

const renderStructuredItemHtml = (
  item: SignatureItem,
  accentColor: string | undefined
): string | undefined => {
  const linkStyle = renderLinkStyle(accentColor);

  switch (item.kind) {
    case "link": {
      const href = normalizeSignatureUrl(item.value);

      if (href === undefined) {
        return undefined;
      }

      const label =
        item.label.trim().length > 0
          ? item.label.trim()
          : displayUrlLabel(href);

      return `<a href="${escapeHtml(href)}" style="${linkStyle}">${escapeHtml(label)}</a>`;
    }

    case "email": {
      const address = item.value.trim();

      if (address.length === 0) {
        return undefined;
      }

      const label = item.label.trim().length > 0 ? item.label.trim() : address;
      const encodedAddress = encodeURIComponent(address).replaceAll("%40", "@");

      return `<a href="mailto:${escapeHtml(encodedAddress)}" style="${linkStyle}">${escapeHtml(label)}</a>`;
    }

    case "phone": {
      const phone = item.value.trim();

      if (phone.length === 0) {
        return undefined;
      }

      const label = item.label.trim().length > 0 ? item.label.trim() : phone;
      const href = toPhoneHref(phone);

      return href === undefined
        ? `<span style="color:${MUTED_TEXT_COLOR};white-space:nowrap;">${escapeHtml(label)}</span>`
        : `<a href="${escapeHtml(href)}" style="color:${MUTED_TEXT_COLOR};text-decoration:none;white-space:nowrap;">${escapeHtml(label)}</a>`;
    }

    case "text": {
      const text = item.value.trim();

      return text.length === 0
        ? undefined
        : `<span style="color:${MUTED_TEXT_COLOR};white-space:nowrap;">${escapeHtml(text)}</span>`;
    }

    default: {
      return undefined;
    }
  }
};

const renderStructuredItemText = (item: SignatureItem): string | undefined => {
  switch (item.kind) {
    case "link": {
      const href = normalizeSignatureUrl(item.value);

      if (href === undefined) {
        return undefined;
      }

      const label = item.label.trim();

      return label.length > 0 && label !== href ? `${label} (${href})` : href;
    }

    case "email":
    case "phone": {
      const value = item.value.trim();

      if (value.length === 0) {
        return undefined;
      }

      const label = item.label.trim();

      return label.length > 0 && label !== value ? `${label}: ${value}` : value;
    }

    case "text": {
      const text = item.value.trim();

      return text.length === 0 ? undefined : text;
    }

    default: {
      return undefined;
    }
  }
};

const renderImageHtml = (
  image: SignatureImage,
  fallbackAlt: string,
  imageSrc: string
): string => {
  const alt = image.alt.trim().length > 0 ? image.alt.trim() : fallbackAlt;
  let radiusStyle = "";

  if (image.frame === "circle") {
    radiusStyle = "border-radius:9999px;object-fit:cover;";
  } else if (image.frame === "rounded") {
    radiusStyle = "border-radius:10px;object-fit:cover;";
  }

  const imgTag = `<img src="${escapeHtml(imageSrc)}" alt="${escapeHtml(alt)}" width="${image.width}" height="${image.height}" style="display:block;border:0;outline:none;text-decoration:none;width:${image.width}px;height:${image.height}px;${radiusStyle}" />`;

  const href =
    image.href === undefined ? undefined : normalizeSignatureUrl(image.href);

  return href === undefined
    ? imgTag
    : `<a href="${escapeHtml(href)}" style="text-decoration:none;border:0;display:inline-block;">${imgTag}</a>`;
};

const renderCompanyHtml = (
  company: string,
  companyUrl: string | undefined,
  accentColor: string | undefined
): string => {
  if (company.length === 0) {
    return "";
  }

  if (companyUrl === undefined) {
    return escapeHtml(company);
  }

  const style =
    accentColor === undefined
      ? "color:inherit;text-decoration:none;"
      : `color:${accentColor};text-decoration:none;`;

  return `<a href="${escapeHtml(companyUrl)}" style="${style}">${escapeHtml(company)}</a>`;
};

const renderSubtitleHtml = (signature: StructuredEmailSignature): string => {
  const role = signature.role.trim();
  const company = signature.company.trim();

  const companyUrl =
    signature.companyUrl === undefined
      ? undefined
      : normalizeSignatureUrl(signature.companyUrl);

  const companyHtml = renderCompanyHtml(
    company,
    companyUrl,
    signature.accentColor
  );

  if (role.length > 0 && companyHtml.length > 0) {
    return `${escapeHtml(role)} &middot; ${companyHtml}`;
  }

  return role.length > 0 ? escapeHtml(role) : companyHtml;
};

const renderDetailsBlockHtml = (
  signature: StructuredEmailSignature
): string => {
  const rows: string[] = [];
  const name = signature.name.trim();

  if (name.length > 0) {
    rows.push(
      `<div style="font-size:14px;font-weight:600;line-height:1.35;">${escapeHtml(name)}</div>`
    );
  }

  const subtitle = renderSubtitleHtml(signature);

  if (subtitle.length > 0) {
    const topMargin = rows.length > 0 ? "margin-top:2px;" : "";

    rows.push(
      `<div style="font-size:13px;line-height:1.4;color:${MUTED_TEXT_COLOR};${topMargin}">${subtitle}</div>`
    );
  }

  const renderedItems = signature.items.flatMap((item) => {
    const rendered = renderStructuredItemHtml(item, signature.accentColor);

    return rendered === undefined ? [] : [rendered];
  });

  if (renderedItems.length > 0) {
    const topMargin = rows.length > 0 ? "margin-top:6px;" : "";

    rows.push(
      `<div style="font-size:12.5px;line-height:1.6;${topMargin}">${renderedItems.join(SEPARATOR_HTML)}</div>`
    );
  }

  const note = signature.note.trim();

  if (note.length > 0) {
    const topMargin = rows.length > 0 ? "margin-top:6px;" : "";

    rows.push(
      `<div style="font-size:12px;line-height:1.45;color:${MUTED_TEXT_COLOR};${topMargin}">${escapeMultilineHtml(note)}</div>`
    );
  }

  return rows.join("");
};

const renderStructuredPlainText = (
  signature: StructuredEmailSignature
): string => {
  const lines: string[] = [];
  const name = signature.name.trim();

  if (name.length > 0) {
    lines.push(name);
  }

  const role = signature.role.trim();
  const company = signature.company.trim();

  const subtitle = [role, company]
    .filter((part) => part.length > 0)
    .join(" · ");

  if (subtitle.length > 0) {
    lines.push(subtitle);
  }

  const items = signature.items.flatMap((item) => {
    const rendered = renderStructuredItemText(item);

    return rendered === undefined ? [] : [rendered];
  });

  if (items.length > 0) {
    lines.push(items.join(" · "));
  }

  const note = signature.note.trim();

  if (note.length > 0) {
    lines.push(note);
  }

  if (lines.length === 0 && signature.image !== undefined) {
    const alt = signature.image.alt.trim();

    if (alt.length > 0) {
      lines.push(alt);
    }
  }

  return lines.length === 0 ? "" : `-- \n${lines.join("\n")}`;
};

export interface CompileSignatureOptions {
  /** Overrides `cid:<contentId>` for local UI previews. */
  readonly imageSrc?: string;
}

export const compileEmailSignature = (
  rawSignature: EmailSignature,
  options: CompileSignatureOptions = {}
): EmailSignatureBody => {
  const signature = normalizeEmailSignature(rawSignature);

  if (isEmailSignatureEmpty(signature)) {
    return { html: "", text: "" };
  }

  if (signature.mode === "freeform") {
    const trimmedText = signature.text.trimEnd();

    const text = trimmedText.startsWith("-- ")
      ? trimmedText
      : `-- \n${trimmedText}`;

    return {
      html: `<div data-kisa-signature="true" style="margin-top:16px;">${signature.html}</div>`,
      text,
    };
  }

  const dividerColor = signature.accentColor ?? DEFAULT_DIVIDER_COLOR;
  const detailsHtml = renderDetailsBlockHtml(signature);
  const text = renderStructuredPlainText(signature);

  const fallbackAlt =
    signature.name.trim() || signature.company.trim() || "Signature";

  const image = signature.layout === "minimal" ? undefined : signature.image;

  const imageHtml =
    image === undefined
      ? undefined
      : renderImageHtml(
          image,
          fallbackAlt,
          options.imageSrc ?? `cid:${image.contentId}`
        );

  let contentHtml: string;

  if (signature.layout === "minimal") {
    contentHtml = `<table role="presentation" cellpadding="0" cellspacing="0" border="0" style="border-collapse:collapse;font-family:${FONT_STACK};max-width:480px;"><tr><td style="border-top:1px solid ${dividerColor};padding:10px 0 0 0;">${detailsHtml}</td></tr></table>`;
  } else if (signature.layout === "stacked") {
    const imageRow =
      imageHtml === undefined
        ? ""
        : `<tr><td style="padding:0 0 ${detailsHtml.length > 0 ? "10px" : "0"} 0;">${imageHtml}</td></tr>`;

    const detailsRow =
      detailsHtml.length === 0
        ? ""
        : `<tr><td style="padding:0;">${detailsHtml}</td></tr>`;

    contentHtml = `<table role="presentation" cellpadding="0" cellspacing="0" border="0" style="border-collapse:collapse;font-family:${FONT_STACK};max-width:480px;">${imageRow}${detailsRow}</table>`;
  } else if (imageHtml === undefined) {
    contentHtml = `<table role="presentation" cellpadding="0" cellspacing="0" border="0" style="border-collapse:collapse;font-family:${FONT_STACK};max-width:480px;"><tr><td style="border-left:2px solid ${dividerColor};padding:0 0 0 12px;">${detailsHtml}</td></tr></table>`;
  } else if (detailsHtml.length === 0) {
    contentHtml = `<table role="presentation" cellpadding="0" cellspacing="0" border="0" style="border-collapse:collapse;font-family:${FONT_STACK};"><tr><td style="padding:0;">${imageHtml}</td></tr></table>`;
  } else {
    contentHtml = `<table role="presentation" cellpadding="0" cellspacing="0" border="0" style="border-collapse:collapse;font-family:${FONT_STACK};max-width:480px;"><tr><td valign="top" style="padding:0 14px 0 0;vertical-align:top;">${imageHtml}</td><td valign="top" style="border-left:2px solid ${dividerColor};padding:0 0 0 14px;vertical-align:top;">${detailsHtml}</td></tr></table>`;
  }

  return {
    html: `<div data-kisa-signature="true" style="margin-top:16px;">${contentHtml}</div>`,
    text,
  };
};

export const createEmailSignatureSnapshot = (
  accountId: string,
  signature: EmailSignature
): EmailSignatureSnapshot | undefined => {
  const normalized = normalizeEmailSignature(signature);

  if (isEmailSignatureEmpty(normalized)) {
    return undefined;
  }

  const compiled = compileEmailSignature(normalized);

  if (compiled.html.length === 0) {
    return undefined;
  }

  const image =
    normalized.mode === "structured" && normalized.layout !== "minimal"
      ? normalized.image
      : undefined;

  const snapshot: EmailSignatureSnapshot = {
    accountId,
    html: compiled.html,
    text: compiled.text,
  };

  if (image !== undefined) {
    return {
      ...snapshot,
      imageAssetId: image.assetId,
      imageContentId: image.contentId,
    };
  }

  return snapshot;
};

const joinHtml = (prefix: string, suffix: string): string => {
  if (suffix.length === 0) {
    return prefix;
  }

  return prefix.length === 0 ? suffix : `${prefix}${suffix}`;
};

const joinText = (prefix: string, suffix: string): string => {
  if (suffix.length === 0) {
    return prefix;
  }

  return prefix.length === 0 ? suffix : `${prefix}\n\n${suffix}`;
};

export const stitchEmailSignature = (
  body: EmailSignatureBody,
  signature: Pick<EmailSignatureBody, "html" | "text"> | undefined
): EmailSignatureBody => {
  if (
    signature === undefined ||
    (signature.html.trim().length === 0 && signature.text.trim().length === 0)
  ) {
    return body;
  }

  return {
    html: joinHtml(body.html.trimEnd(), signature.html.trim()),
    text: joinText(body.text.trimEnd(), signature.text.trimEnd()),
  };
};

export const replaceSignatureImageSrc = (
  html: string,
  contentId: string | undefined,
  previewUrl: string | null
): string => {
  if (contentId === undefined || previewUrl === null) {
    return html;
  }

  return html.replaceAll(
    `src="cid:${escapeHtml(contentId)}"`,
    `src="${escapeHtml(previewUrl)}"`
  );
};
