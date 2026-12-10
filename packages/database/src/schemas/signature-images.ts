import {
  blob,
  index,
  integer,
  sqliteTable,
  text,
} from "drizzle-orm/sqlite-core";

/**
 * Local images embedded into an account's email signature. Both the normalized
 * uncropped source (for later shape/size edits) and the 2x Retina email-ready
 * bytes (with circle/rounded alpha masks pre-baked) stay encrypted in SQLite.
 * Rows remain while referenced by the account's signature or by any saved or
 * scheduled draft snapshot, and leave with the account on disconnect.
 */
export const signatureImages = sqliteTable(
  "signature_images",
  {
    accountEmail: text("account_email").notNull(),
    contentId: text("content_id").notNull(),
    createdAt: integer("created_at").notNull(),
    filename: text("filename").notNull(),
    height: integer("height").notNull(),
    id: text("id").primaryKey(),
    mediaType: text("media_type").notNull(),
    renderedData: blob("rendered_data", { mode: "buffer" }).notNull(),
    size: integer("size").notNull(),
    sourceData: blob("source_data", { mode: "buffer" }).notNull(),
    width: integer("width").notNull(),
  },
  (table) => [index("signature_images_account_idx").on(table.accountEmail)]
);
