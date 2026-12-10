import { useEffect, useState } from "react";

import type { SettingsApi } from "@/platform/desktop";
import { getSettingsApi } from "@/platform/desktop";

export interface LoadedSignatureImagePreview {
  readonly dataUrl: string;
  readonly height: number;
  readonly width: number;
}

const MAX_CACHE_ENTRIES = 32;
const previewCache = new Map<string, LoadedSignatureImagePreview>();

const pendingLoads = new Map<
  string,
  Promise<LoadedSignatureImagePreview | null>
>();

export const bytesToDataUrl = (
  bytes: Uint8Array,
  mediaType: string
): string => {
  const chunkSize = 0x80_00;
  const chunks: string[] = [];

  for (let offset = 0; offset < bytes.length; offset += chunkSize) {
    const slice = bytes.subarray(offset, offset + chunkSize);
    let binary = "";

    for (const byte of slice) {
      binary += String.fromCodePoint(byte);
    }

    chunks.push(binary);
  }

  return `data:${mediaType};base64,${btoa(chunks.join(""))}`;
};

const cacheKey = (
  accountId: string,
  assetId: string,
  variant: "rendered" | "source"
): string => `${accountId}\u0000${assetId}\u0000${variant}`;

const rememberPreview = (
  key: string,
  value: LoadedSignatureImagePreview
): void => {
  if (previewCache.has(key)) {
    previewCache.delete(key);
  } else if (previewCache.size >= MAX_CACHE_ENTRIES) {
    const oldest = previewCache.keys().next().value;

    if (oldest !== undefined) {
      previewCache.delete(oldest);
    }
  }

  previewCache.set(key, value);
};

export const loadCachedSignatureImagePreview = async (
  settingsApi: SettingsApi,
  accountId: string,
  assetId: string,
  variant: "rendered" | "source"
): Promise<LoadedSignatureImagePreview | null> => {
  const key = cacheKey(accountId, assetId, variant);
  const cached = previewCache.get(key);

  if (cached !== undefined) {
    return cached;
  }

  const inFlight = pendingLoads.get(key);

  if (inFlight !== undefined) {
    return await inFlight;
  }

  const load = (async (): Promise<LoadedSignatureImagePreview | null> => {
    try {
      const reply = await settingsApi.loadSignatureImagePreview({
        accountId,
        assetId,
        variant,
      });

      if (!reply.ok) {
        return null;
      }

      const loaded: LoadedSignatureImagePreview = {
        dataUrl: bytesToDataUrl(
          Uint8Array.from(reply.data.bytes),
          reply.data.mediaType
        ),
        height: reply.data.height,
        width: reply.data.width,
      };

      rememberPreview(key, loaded);

      return loaded;
    } catch {
      return null;
    }
  })();

  pendingLoads.set(key, load);

  try {
    return await load;
  } finally {
    if (pendingLoads.get(key) === load) {
      pendingLoads.delete(key);
    }
  }
};

export const useSignatureImagePreview = (
  accountId: string | undefined,
  assetId: string | undefined,
  variant: "rendered" | "source" = "rendered",
  settingsApiOverride?: SettingsApi
): LoadedSignatureImagePreview | null => {
  const key =
    accountId !== undefined && assetId !== undefined
      ? cacheKey(accountId, assetId, variant)
      : null;

  const cached = key === null ? null : (previewCache.get(key) ?? null);

  const [loaded, setLoaded] = useState<{
    readonly key: string;
    readonly value: LoadedSignatureImagePreview | null;
  } | null>(null);

  useEffect(() => {
    if (accountId === undefined || assetId === undefined || key === null) {
      return;
    }

    if (previewCache.has(key)) {
      return;
    }

    const api = settingsApiOverride ?? getSettingsApi();

    if (api === undefined) {
      return;
    }

    let active = true;

    const loadPreview = async (): Promise<void> => {
      const result = await loadCachedSignatureImagePreview(
        api,
        accountId,
        assetId,
        variant
      );

      if (active) {
        setLoaded({ key, value: result });
      }
    };

    void loadPreview();

    return () => {
      active = false;
    };
  }, [accountId, assetId, key, settingsApiOverride, variant]);

  if (key === null) {
    return null;
  }

  if (cached !== null) {
    return cached;
  }

  return loaded?.key === key ? loaded.value : null;
};
