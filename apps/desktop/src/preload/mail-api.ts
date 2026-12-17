import { ipcRenderer, webUtils } from "electron";

import type { DesktopBridge } from "../shared/ipc/bridge";
import {
  MAIL_INDEX_PROGRESS_CHANNEL,
  MAIL_LABEL_CATALOG_CHANGED_CHANNEL,
  MAIL_BULK_MUTATE_THREADS_CHANNEL,
  MAIL_COPY_ONE_TIME_CODE_CHANNEL,
  MAIL_CREATE_LABEL_CHANNEL,
  MAIL_DELETE_LABEL_CHANNEL,
  MAIL_UPDATE_LABEL_CHANNEL,
  MAIL_DELETE_THREAD_FOREVER_CHANNEL,
  MAIL_GET_UNREAD_COUNTS_CHANNEL,
  MAIL_GET_UNREAD_LABELS_CHANNEL,
  MAIL_DISCARD_DRAFT_CHANNEL,
  MAIL_DRAFT_CHANGED_CHANNEL,
  MAIL_LIST_CACHED_THREAD_PAGE_CHANNEL,
  MAIL_LIST_LABELS_CHANNEL,
  MAIL_LIST_SENDERS_CHANNEL,
  MAIL_LIST_TRUSTED_IMAGE_SENDERS_CHANNEL,
  MAIL_LIST_STASHED_DRAFTS_CHANNEL,
  MAIL_LOAD_OUTGOING_INLINE_IMAGE_PREVIEW_CHANNEL,
  MAIL_LOAD_THREAD_CHANNEL,
  MAIL_LOAD_THREAD_DRAFT_CHANNEL,
  MAIL_CANCEL_SEND_CHANNEL,
  MAIL_MARK_THREAD_NOT_SPAM_CHANNEL,
  MAIL_REPORT_THREAD_SPAM_CHANNEL,
  MAIL_OPEN_ATTACHMENT_PREVIEW_CHANNEL,
  MAIL_PREPARE_OUTGOING_ATTACHMENTS_CHANNEL,
  MAIL_REINDEX_CHANNEL,
  MAIL_SAVE_ATTACHMENT_CHANNEL,
  MAIL_SAVE_DRAFT_CHANNEL,
  MAIL_SEARCH_THREADS_CHANNEL,
  MAIL_AUTHORIZE_OUTGOING_ATTACHMENTS_CHANNEL,
  MAIL_SEND_MESSAGE_CHANNEL,
  MAIL_SEND_THREAD_MESSAGE_CHANNEL,
  MAIL_SET_THREAD_LABEL_CHANNEL,
  MAIL_SET_THREAD_READ_CHANNEL,
  MAIL_SYNC_LABELS_CHANNEL,
  MAIL_SYNC_STATUS_CHANNEL,
  MAIL_THREAD_LIST_UPDATED_CHANNEL,
  MAIL_TRASH_THREAD_CHANNEL,
  MAIL_TRUST_IMAGE_SENDER_CHANNEL,
  MAIL_TRUSTED_IMAGE_SENDERS_CHANGED_CHANNEL,
} from "../shared/ipc/channels";
import {
  MailIndexProgressList,
  MailLabelCatalogChanged,
  MailSyncStatus,
  MailThreadListUpdated,
  MailTrustedImageSendersReply,
  MailDraftChanged,
} from "../shared/ipc/mail";
import { subscribe } from "./subscribe";

export const mailApi: Pick<
  DesktopBridge,
  | "discardMailDraft"
  | "bulkMutateThreads"
  | "authorizeOutgoingAttachments"
  | "copyOneTimeCode"
  | "createLabel"
  | "deleteLabel"
  | "updateLabel"
  | "deleteThreadForever"
  | "getMailIndexProgress"
  | "getMailSyncStatus"
  | "getUnreadCounts"
  | "getUnreadLabels"
  | "listCachedThreadPage"
  | "listLabels"
  | "listSenders"
  | "listStashedDrafts"
  | "listTrustedImageSenders"
  | "loadOutgoingInlineImagePreview"
  | "loadThread"
  | "loadThreadDraft"
  | "markThreadNotSpam"
  | "reportThreadSpam"
  | "openAttachmentPreview"
  | "prepareOutgoingAttachments"
  | "reindexMail"
  | "onMailDraftChanged"
  | "onMailIndexProgressChanged"
  | "onMailLabelCatalogChanged"
  | "onMailSyncStatusChanged"
  | "onMailThreadListUpdated"
  | "onTrustedImageSendersChanged"
  | "searchMail"
  | "saveAttachment"
  | "saveMailDraft"
  | "cancelSend"
  | "sendMessage"
  | "sendThreadMessage"
  | "setThreadLabel"
  | "setThreadReadState"
  | "syncLabels"
  | "trashThread"
  | "trustImageSender"
> = {
  authorizeOutgoingAttachments: (files) =>
    ipcRenderer.invoke(MAIL_AUTHORIZE_OUTGOING_ATTACHMENTS_CHANNEL, {
      // Renderer-created File objects have no Electron-backed path. Only files
      // selected or dropped by the user can cross this narrow preload boundary.
      files: files.map((file) => ({
        mediaType: file.type,
        path: webUtils.getPathForFile(file),
      })),
    }),
  bulkMutateThreads: (request) =>
    ipcRenderer.invoke(MAIL_BULK_MUTATE_THREADS_CHANNEL, request),
  copyOneTimeCode: (request) =>
    ipcRenderer.invoke(MAIL_COPY_ONE_TIME_CODE_CHANNEL, request),
  createLabel: (request) =>
    ipcRenderer.invoke(MAIL_CREATE_LABEL_CHANNEL, request),
  deleteLabel: (request) =>
    ipcRenderer.invoke(MAIL_DELETE_LABEL_CHANNEL, request),
  deleteThreadForever: (request) =>
    ipcRenderer.invoke(MAIL_DELETE_THREAD_FOREVER_CHANNEL, request),
  discardMailDraft: (request) =>
    ipcRenderer.invoke(MAIL_DISCARD_DRAFT_CHANNEL, request),
  getMailIndexProgress: () => ipcRenderer.invoke(MAIL_INDEX_PROGRESS_CHANNEL),
  getMailSyncStatus: () => ipcRenderer.invoke(MAIL_SYNC_STATUS_CHANNEL),
  getUnreadCounts: (request) =>
    ipcRenderer.invoke(MAIL_GET_UNREAD_COUNTS_CHANNEL, request),
  getUnreadLabels: (request) =>
    ipcRenderer.invoke(MAIL_GET_UNREAD_LABELS_CHANNEL, request),
  listCachedThreadPage: (request) =>
    ipcRenderer.invoke(MAIL_LIST_CACHED_THREAD_PAGE_CHANNEL, request),
  listLabels: (request) =>
    ipcRenderer.invoke(MAIL_LIST_LABELS_CHANNEL, request),
  listSenders: (request) =>
    ipcRenderer.invoke(MAIL_LIST_SENDERS_CHANNEL, request),
  listStashedDrafts: (request) =>
    ipcRenderer.invoke(MAIL_LIST_STASHED_DRAFTS_CHANNEL, request),
  listTrustedImageSenders: () =>
    ipcRenderer.invoke(MAIL_LIST_TRUSTED_IMAGE_SENDERS_CHANNEL),
  loadOutgoingInlineImagePreview: (request) =>
    ipcRenderer.invoke(
      MAIL_LOAD_OUTGOING_INLINE_IMAGE_PREVIEW_CHANNEL,
      request
    ),
  loadThread: (request) =>
    ipcRenderer.invoke(MAIL_LOAD_THREAD_CHANNEL, request),
  loadThreadDraft: (request) =>
    ipcRenderer.invoke(MAIL_LOAD_THREAD_DRAFT_CHANNEL, request),
  markThreadNotSpam: (request) =>
    ipcRenderer.invoke(MAIL_MARK_THREAD_NOT_SPAM_CHANNEL, request),
  reportThreadSpam: (request) =>
    ipcRenderer.invoke(MAIL_REPORT_THREAD_SPAM_CHANNEL, request),
  onMailDraftChanged: (listener) =>
    subscribe(MAIL_DRAFT_CHANGED_CHANNEL, MailDraftChanged, listener),
  onMailIndexProgressChanged: (listener) =>
    subscribe(MAIL_INDEX_PROGRESS_CHANNEL, MailIndexProgressList, listener),
  onMailLabelCatalogChanged: (listener) =>
    subscribe(
      MAIL_LABEL_CATALOG_CHANGED_CHANNEL,
      MailLabelCatalogChanged,
      listener
    ),
  onMailSyncStatusChanged: (listener) =>
    subscribe(MAIL_SYNC_STATUS_CHANNEL, MailSyncStatus, listener),
  onMailThreadListUpdated: (listener) =>
    subscribe(
      MAIL_THREAD_LIST_UPDATED_CHANNEL,
      MailThreadListUpdated,
      listener
    ),
  onTrustedImageSendersChanged: (listener) =>
    subscribe(
      MAIL_TRUSTED_IMAGE_SENDERS_CHANGED_CHANNEL,
      MailTrustedImageSendersReply,
      listener
    ),
  openAttachmentPreview: (request) =>
    ipcRenderer.invoke(MAIL_OPEN_ATTACHMENT_PREVIEW_CHANNEL, request),
  prepareOutgoingAttachments: (request) =>
    ipcRenderer.invoke(MAIL_PREPARE_OUTGOING_ATTACHMENTS_CHANNEL, request),
  reindexMail: (request) => ipcRenderer.invoke(MAIL_REINDEX_CHANNEL, request),
  saveAttachment: (request) =>
    ipcRenderer.invoke(MAIL_SAVE_ATTACHMENT_CHANNEL, request),
  saveMailDraft: (request) =>
    ipcRenderer.invoke(MAIL_SAVE_DRAFT_CHANNEL, request),
  searchMail: (request) =>
    ipcRenderer.invoke(MAIL_SEARCH_THREADS_CHANNEL, request),
  cancelSend: (request) =>
    ipcRenderer.invoke(MAIL_CANCEL_SEND_CHANNEL, request),
  sendMessage: (request) =>
    ipcRenderer.invoke(MAIL_SEND_MESSAGE_CHANNEL, request),
  sendThreadMessage: (request) =>
    ipcRenderer.invoke(MAIL_SEND_THREAD_MESSAGE_CHANNEL, request),
  setThreadLabel: (request) =>
    ipcRenderer.invoke(MAIL_SET_THREAD_LABEL_CHANNEL, request),
  setThreadReadState: (request) =>
    ipcRenderer.invoke(MAIL_SET_THREAD_READ_CHANNEL, request),
  syncLabels: (request) =>
    ipcRenderer.invoke(MAIL_SYNC_LABELS_CHANNEL, request),
  trashThread: (request) =>
    ipcRenderer.invoke(MAIL_TRASH_THREAD_CHANNEL, request),
  trustImageSender: (request) =>
    ipcRenderer.invoke(MAIL_TRUST_IMAGE_SENDER_CHANNEL, request),
  updateLabel: (request) =>
    ipcRenderer.invoke(MAIL_UPDATE_LABEL_CHANNEL, request),
};
