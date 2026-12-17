export type AppInstallChannel =
  | 'scoop'
  | 'homebrew'
  | 'github-portable'
  | 'github-macos-app'
  | 'github-appimage'
  | 'github-deb'
  | 'dev';

export interface AppRuntimeInfo {
  appName: string;
  version: string;
  os: string;
  arch: string;
  installChannel: AppInstallChannel;
  installChannelLabel: string;
  exePath: string;
  repoUrl: string;
  releasesUrl: string;
  packageManagerCommand?: string | null;
}

export interface AppUpdateCheckResult {
  currentVersion: string;
  latestVersion: string;
  hasUpdate: boolean;
  installChannel: AppInstallChannel;
  installChannelLabel: string;
  updateStrategy: 'package-manager' | 'github-download' | 'manual';
  packageManagerCommand?: string | null;
  releaseTitle: string;
  releaseNotes: string;
  releaseUrl: string;
  publishedAt?: string | null;
  assetName?: string | null;
  assetDownloadUrl?: string | null;
  assetSize?: number | null;
  assetSha256?: string | null;
}

export type AppUpdatePhase =
  | 'checking'
  | 'syncing-pm'
  | 'downloading'
  | 'verifying'
  | 'extracting'
  | 'restarting'
  | 'done'
  | 'error';

export interface AppUpdateProgressEvent {
  phase: AppUpdatePhase;
  message: string;
  downloadedBytes?: number | null;
  totalBytes?: number | null;
  percent?: number | null;
}
