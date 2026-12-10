import type { RemoteDatabaseClient } from "@repo/database/remote-client";
import { signatureImages } from "@repo/database/schemas";
import { and, eq } from "drizzle-orm";

import type { OutgoingAttachment } from "../mail/engine/outgoing-message";

export const readSignatureImageForSend = async (
  database: Pick<RemoteDatabaseClient, "select">,
  accountId: string,
  assetId: string
): Promise<OutgoingAttachment | undefined> => {
  const [row] = await database
    .select({
      contentId: signatureImages.contentId,
      filename: signatureImages.filename,
      mediaType: signatureImages.mediaType,
      renderedData: signatureImages.renderedData,
    })
    .from(signatureImages)
    .where(
      and(
        eq(signatureImages.accountEmail, accountId),
        eq(signatureImages.id, assetId)
      )
    )
    .limit(1)
    .all();

  if (row === undefined) {
    return undefined;
  }

  return {
    bytes: new Uint8Array(row.renderedData),
    contentId: row.contentId,
    filename: row.filename,
    mediaType: row.mediaType,
  };
};
