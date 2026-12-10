import { integer, sqliteTable, text } from "drizzle-orm/sqlite-core";

export interface StoredSignatureImage {
  readonly alt: string;
  readonly assetId: string;
  readonly contentId: string;
  readonly frame: "circle" | "logo" | "rounded";
  readonly height: number;
  readonly href?: string;
  readonly size: "lg" | "md" | "sm";
  readonly width: number;
}

export interface StoredSignatureItem {
  readonly id: string;
  readonly kind: "email" | "link" | "phone" | "text";
  readonly label: string;
  readonly value: string;
}

export interface StoredStructuredEmailSignature {
  readonly accentColor?: string;
  readonly company: string;
  readonly companyUrl?: string;
  readonly image?: StoredSignatureImage;
  readonly includeOnReplies: boolean;
  readonly items: readonly StoredSignatureItem[];
  readonly layout: "minimal" | "split" | "stacked";
  readonly mode: "structured";
  readonly name: string;
  readonly note: string;
  readonly role: string;
}

export interface StoredFreeformEmailSignature {
  readonly html: string;
  readonly includeOnReplies: boolean;
  readonly mode: "freeform";
  readonly text: string;
}

/** Legacy rows written before structured signatures existed carry only `{ html, text }`. */
export interface StoredLegacyEmailSignature {
  readonly html: string;
  readonly text: string;
}

export type StoredEmailSignature =
  | StoredFreeformEmailSignature
  | StoredLegacyEmailSignature
  | StoredStructuredEmailSignature;

export const accountSettings = sqliteTable("account_settings", {
  accountEmail: text("account_email").primaryKey(),
  categorizationEnabled: integer("categorization_enabled", {
    mode: "boolean",
  })
    .notNull()
    .default(false),
  emailSignature: text("email_signature", { mode: "json" })
    .$type<StoredEmailSignature>()
    .notNull()
    .default({ html: "", text: "" }),
  notificationsEnabled: integer("notifications_enabled", { mode: "boolean" })
    .notNull()
    .default(true),
  showSystemLabels: integer("show_system_labels", { mode: "boolean" })
    .notNull()
    .default(true),
  spamLastCheckedAt: integer("spam_last_checked_at").notNull().default(0),
  updatedAt: integer("updated_at").notNull(),
});
