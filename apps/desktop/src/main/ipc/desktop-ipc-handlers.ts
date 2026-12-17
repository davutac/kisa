import * as Effect from "effect/Effect";

import { DesktopIpc } from "./desktop-ipc";
import {
  cancelMicrosoftAccountSignIn,
  closeAccountSetupWindow,
  signInMicrosoftAccount,
  submitPasswordAccount,
} from "./methods/account-setup";
import {
  disconnectAccount,
  listAccounts,
  openAccountSetup,
  openAccountSignIn,
  reorderAccounts,
  updateAccountName,
} from "./methods/accounts";
import {
  categorizeMailThread,
  cleanupDraft,
  generateReply,
  getAiWritingSettings,
  listAiProviders,
  updateAiWritingSettings,
} from "./methods/ai";
import { openThreadWindow, startApp, updateAppSettings } from "./methods/app";
import { setAppTheme } from "./methods/app-theme";
import {
  getLoginItemSettings,
  setLoginItemSettings,
} from "./methods/login-item-settings";
import {
  authorizeOutgoingAttachments,
  bulkMutate,
  createLabel,
  deleteLabel,
  deleteForever,
  discardDraft,
  getUnreadCounts,
  getSyncStatus,
  getUnreadLabels,
  loadAttachmentPreview,
  loadOutgoingInlineImagePreview,
  listCachedPage,
  listImageSenders,
  listLabels,
  listSenders,
  listStashedDrafts,
  loadThread,
  loadThreadDraft,
  openAttachmentPreview,
  markThreadNotSpam,
  prepareOutgoingAttachments,
  reportThreadSpam,
  searchThreads,
  saveAttachment,
  saveAttachmentPreview,
  saveDraft,
  cancelSend,
  sendNew,
  sendThread,
  setLabel,
  setReadState,
  syncLabels,
  trash,
  trustImages,
  updateLabel,
} from "./methods/mail";
import { copyOneTimeCode } from "./methods/mail-code";
import { getIndexProgress, reindexMail } from "./methods/mail-index";
import {
  beginScheduledMailEdit,
  cancelScheduledMailToStash,
  discardScheduledMail,
  finishScheduledMailEdit,
  getScheduledMailAttentionCount,
  listScheduledMailPage,
  scheduleMail,
  sendScheduledMailNow,
  setScheduledMailOutcomeReadiness,
} from "./methods/scheduled-mail";
import {
  beginImport,
  cancelImport,
  discardImport,
  dropImportFile,
  exportRecoveryKey,
  getImportStatus,
  importExistingDatabase,
  listSettings,
  loadSignatureImagePreview,
  restartForImport,
  selectImportFile,
  stageSignatureImage,
  updateSettings,
} from "./methods/settings";
import {
  deleteTemplate,
  listTemplates,
  saveTemplate,
} from "./methods/templates";
import { check, download, getStatus, install } from "./methods/updates";

export const installDesktopIpcHandlers = Effect.fn(
  "desktop.ipc.installHandlers"
)(function* installDesktopIpcHandlers() {
  const ipc = yield* DesktopIpc;

  yield* ipc.handle(listAiProviders);
  yield* ipc.handle(getAiWritingSettings);
  yield* ipc.handle(updateAiWritingSettings);
  yield* ipc.handle(generateReply);
  yield* ipc.handle(cleanupDraft);
  yield* ipc.handle(categorizeMailThread);
  yield* ipc.handle(startApp);
  yield* ipc.handle(openThreadWindow);
  yield* ipc.handle(getLoginItemSettings);
  yield* ipc.handle(setLoginItemSettings);
  yield* ipc.handle(updateAppSettings);
  yield* ipc.handle(setAppTheme);
  yield* ipc.handle(listAccounts);
  yield* ipc.handle(reorderAccounts);
  yield* ipc.handle(updateAccountName);
  yield* ipc.handle(disconnectAccount);
  yield* ipc.handle(openAccountSetup);
  yield* ipc.handle(openAccountSignIn);
  yield* ipc.handle(submitPasswordAccount);
  yield* ipc.handle(signInMicrosoftAccount);
  yield* ipc.handle(cancelMicrosoftAccountSignIn);
  yield* ipc.handle(closeAccountSetupWindow);
  yield* ipc.handle(listTemplates);
  yield* ipc.handle(saveTemplate);
  yield* ipc.handle(deleteTemplate);
  yield* ipc.handle(getSyncStatus);
  yield* ipc.handle(getIndexProgress);
  yield* ipc.handle(reindexMail);
  yield* ipc.handle(getUnreadCounts);
  yield* ipc.handle(getUnreadLabels);
  yield* ipc.handle(listCachedPage);
  yield* ipc.handle(copyOneTimeCode);
  yield* ipc.handle(listLabels);
  yield* ipc.handle(createLabel);
  yield* ipc.handle(deleteLabel);
  yield* ipc.handle(updateLabel);
  yield* ipc.handle(syncLabels);
  yield* ipc.handle(loadThread);
  yield* ipc.handle(listStashedDrafts);
  yield* ipc.handle(loadThreadDraft);
  yield* ipc.handle(saveDraft);
  yield* ipc.handle(discardDraft);
  yield* ipc.handle(openAttachmentPreview);
  yield* ipc.handle(authorizeOutgoingAttachments);
  yield* ipc.handle(prepareOutgoingAttachments);
  yield* ipc.handle(loadOutgoingInlineImagePreview);
  yield* ipc.handle(saveAttachment);
  yield* ipc.handle(loadAttachmentPreview);
  yield* ipc.handle(saveAttachmentPreview);
  yield* ipc.handle(searchThreads);
  yield* ipc.handle(sendNew);
  yield* ipc.handle(sendThread);
  yield* ipc.handle(cancelSend);
  yield* ipc.handle(listSenders);
  yield* ipc.handle(bulkMutate);
  yield* ipc.handle(setLabel);
  yield* ipc.handle(setReadState);
  yield* ipc.handle(trash);
  yield* ipc.handle(deleteForever);
  yield* ipc.handle(markThreadNotSpam);
  yield* ipc.handle(reportThreadSpam);
  yield* ipc.handle(listImageSenders);
  yield* ipc.handle(trustImages);
  yield* ipc.handle(listScheduledMailPage);
  yield* ipc.handle(getScheduledMailAttentionCount);
  yield* ipc.handle(scheduleMail);
  yield* ipc.handle(beginScheduledMailEdit);
  yield* ipc.handle(finishScheduledMailEdit);
  yield* ipc.handle(cancelScheduledMailToStash);
  yield* ipc.handle(discardScheduledMail);
  yield* ipc.handle(sendScheduledMailNow);
  yield* ipc.handle(setScheduledMailOutcomeReadiness);
  yield* ipc.handle(beginImport);
  yield* ipc.handle(cancelImport);
  yield* ipc.handle(dropImportFile);
  yield* ipc.handle(exportRecoveryKey);
  yield* ipc.handle(importExistingDatabase);
  yield* ipc.handle(getImportStatus);
  yield* ipc.handle(discardImport);
  yield* ipc.handle(restartForImport);
  yield* ipc.handle(selectImportFile);
  yield* ipc.handle(listSettings);
  yield* ipc.handle(loadSignatureImagePreview);
  yield* ipc.handle(stageSignatureImage);
  yield* ipc.handle(updateSettings);
  yield* ipc.handle(getStatus);
  yield* ipc.handle(check);
  yield* ipc.handle(download);
  yield* ipc.handle(install);
});
