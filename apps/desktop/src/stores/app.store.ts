import { create } from 'zustand';
import type {
  AppRuntimeInfo,
  AppUpdateCheckResult,
  AppUpdateProgressEvent,
} from '@xiziterm/shared';

declare const __APP_VERSION__: string | undefined;

export const FALLBACK_APP_VERSION: string =
  typeof __APP_VERSION__ === 'string' && __APP_VERSION__
    ? __APP_VERSION__
    : '0.2.3';

export type SettingsTabId = 'preferences' | 'update' | 'about';

interface AppInfoStoreState {
  info: AppRuntimeInfo | null;
  loadingInfo: boolean;
  updateCheck: AppUpdateCheckResult | null;
  checkingUpdate: boolean;
  installingUpdate: boolean;
  updateProgress: AppUpdateProgressEvent | null;
  updateError: string | null;
  lastCheckedAt: number | null;

  loadInfo: () => Promise<AppRuntimeInfo | null>;
  checkForUpdates: (options?: {
    silent?: boolean;
  }) => Promise<AppUpdateCheckResult | null>;
  installUpdate: () => Promise<boolean>;
  openExternalUrl: (url: string) => Promise<void>;
  clearUpdateError: () => void;
}

let progressUnsubscribe: (() => void) | null = null;

function ensureProgressSubscription(
  onEvent: (ev: AppUpdateProgressEvent) => void
) {
  if (progressUnsubscribe) return;
  if (typeof window === 'undefined' || !window.xiziterm?.app) return;
  progressUnsubscribe = window.xiziterm.app.onUpdateProgress(onEvent);
}

export const useAppInfoStore = create<AppInfoStoreState>((set, get) => ({
  info: null,
  loadingInfo: false,
  updateCheck: null,
  checkingUpdate: false,
  installingUpdate: false,
  updateProgress: null,
  updateError: null,
  lastCheckedAt: null,

  loadInfo: async () => {
    const existing = get().info;
    if (existing) return existing;
    if (get().loadingInfo) return null;

    ensureProgressSubscription((ev) => {
      set({
        updateProgress: ev,
        ...(ev.phase === 'error'
          ? { installingUpdate: false, updateError: ev.message }
          : {}),
      });
    });

    set({ loadingInfo: true });
    try {
      const info = await window.xiziterm.app.getInfo();
      set({ info, loadingInfo: false });
      return info;
    } catch {
      set({ loadingInfo: false });
      return null;
    }
  },

  checkForUpdates: async (options) => {
    if (get().checkingUpdate || get().installingUpdate) {
      return get().updateCheck;
    }
    const silent = Boolean(options?.silent);
    set({
      checkingUpdate: true,
      ...(silent ? {} : { updateError: null }),
    });

    try {
      const res = await window.xiziterm.app.checkUpdate();
      if (!res.ok || !res.data) {
        set({
          checkingUpdate: false,
          ...(silent
            ? {}
            : { updateError: res.error ?? '检查新版本失败，请稍后重试' }),
        });
        return null;
      }
      set({
        updateCheck: res.data,
        checkingUpdate: false,
        updateError: null,
        lastCheckedAt: Date.now(),
      });
      return res.data;
    } catch (err) {
      set({
        checkingUpdate: false,
        ...(silent
          ? {}
          : {
              updateError:
                err instanceof Error ? err.message : '检查新版本失败',
            }),
      });
      return null;
    }
  },

  installUpdate: async () => {
    if (get().installingUpdate) return false;

    ensureProgressSubscription((ev) => {
      set({
        updateProgress: ev,
        ...(ev.phase === 'error'
          ? { installingUpdate: false, updateError: ev.message }
          : {}),
      });
    });

    set({
      installingUpdate: true,
      updateError: null,
      updateProgress: {
        phase: 'checking',
        message: '正在初始化自动升级任务...',
        percent: 5,
      },
    });

    try {
      const res = await window.xiziterm.app.installUpdate();
      if (!res.ok) {
        set({
          installingUpdate: false,
          updateError: res.error ?? '自动升级执行失败',
        });
        return false;
      }
      return true;
    } catch (err) {
      set({
        installingUpdate: false,
        updateError: err instanceof Error ? err.message : '自动升级执行失败',
      });
      return false;
    }
  },

  openExternalUrl: async (url: string) => {
    try {
      const res = await window.xiziterm.app.openExternalUrl(url);
      if (!res.ok) {
        window.open(url, '_blank', 'noopener,noreferrer');
      }
    } catch {
      window.open(url, '_blank', 'noopener,noreferrer');
    }
  },

  clearUpdateError: () => set({ updateError: null }),
}));
