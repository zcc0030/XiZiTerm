import * as React from 'react';
import {
  AlertCircle,
  ArrowUpCircle,
  Check,
  CheckCircle2,
  Copy,
  Download,
  ExternalLink,
  Info,
  Loader2,
  PackageCheck,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Terminal,
} from 'lucide-react';
import type { AppInstallChannel } from '@xiziterm/shared';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { ModalDialog } from '@/components/ui/dialog';
import { useAppInfoStore } from '@/stores/app.store';
import { useVaultStore } from '@/stores/vault.store';

function formatBytes(bytes?: number | null): string {
  if (!bytes || bytes <= 0) return '';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function formatPlatform(os?: string, arch?: string): string {
  const osLabel =
    os === 'windows'
      ? 'Windows'
      : os === 'macos'
        ? 'macOS'
        : os === 'linux'
          ? 'Linux'
          : os || 'Unknown OS';
  const archLabel =
    arch === 'aarch64'
      ? 'arm64 (Apple Silicon / ARM64)'
      : arch === 'x86_64'
        ? 'x64 (64-bit)'
        : arch || '';
  return archLabel ? `${osLabel} · ${archLabel}` : osLabel;
}

function formatDateTime(isoOrMs?: string | number | null): string {
  if (!isoOrMs) return '';
  const d = new Date(isoOrMs);
  if (Number.isNaN(d.getTime())) return '';
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(
    d.getHours()
  )}:${pad(d.getMinutes())}`;
}

function describeChannelMechanism(channel?: AppInstallChannel): {
  badgeVariant: 'cyan' | 'emerald' | 'amber' | 'default';
  summary: string;
  primaryButtonLabel: string;
} {
  switch (channel) {
    case 'scoop':
      return {
        badgeVariant: 'emerald',
        summary:
          '已识别为 Windows Scoop 包管理器安装：点击升级将自动同步 Scoop 软件源，并在安全关闭当前进程后后台调用 scoop update xiziterm 完成升级与自动重启。',
        primaryButtonLabel: '调用 Scoop 自动升级并重启',
      };
    case 'homebrew':
      return {
        badgeVariant: 'emerald',
        summary:
          '已识别为 macOS Homebrew Cask 安装：点击升级将自动同步 Homebrew 软件源，并在后台调用 brew upgrade --cask xiziterm 完成升级、清理隔离属性并自动重启。',
        primaryButtonLabel: '调用 Homebrew 自动升级并重启',
      };
    case 'github-portable':
    case 'github-macos-app':
    case 'github-appimage':
    case 'github-deb':
      return {
        badgeVariant: 'cyan',
        summary:
          '已识别为 GitHub 官方独立安装包：点击升级将从 GitHub Releases 自动流式下载匹配架构的新版安装包、完成 SHA-256 完整性校验，安全退出后自动热替换并重启。',
        primaryButtonLabel: '自动下载新版本并重启更新',
      };
    default:
      return {
        badgeVariant: 'amber',
        summary:
          '当前处于本地开发编译目录 (cargo / tauri dev)：支持在线检测远端最新版本与更新日志，正式环境将按 Scoop / Homebrew / GitHub 渠道执行自动升级。',
        primaryButtonLabel: '前往 GitHub Releases 查看正式版',
      };
  }
}

export function SoftwareUpdateSection() {
  const info = useAppInfoStore((s) => s.info);
  const updateCheck = useAppInfoStore((s) => s.updateCheck);
  const checkingUpdate = useAppInfoStore((s) => s.checkingUpdate);
  const installingUpdate = useAppInfoStore((s) => s.installingUpdate);
  const updateProgress = useAppInfoStore((s) => s.updateProgress);
  const updateError = useAppInfoStore((s) => s.updateError);
  const lastCheckedAt = useAppInfoStore((s) => s.lastCheckedAt);
  const loadInfo = useAppInfoStore((s) => s.loadInfo);
  const checkForUpdates = useAppInfoStore((s) => s.checkForUpdates);
  const installUpdate = useAppInfoStore((s) => s.installUpdate);
  const openExternalUrl = useAppInfoStore((s) => s.openExternalUrl);

  const [copiedCmd, setCopiedCmd] = React.useState(false);

  React.useEffect(() => {
    void loadInfo();
    if (!lastCheckedAt && !checkingUpdate) {
      void checkForUpdates();
    }
  }, [loadInfo, lastCheckedAt, checkingUpdate, checkForUpdates]);

  const currentChannel =
    updateCheck?.installChannel ?? info?.installChannel ?? 'github-portable';
  const channelLabel =
    updateCheck?.installChannelLabel ??
    info?.installChannelLabel ??
    '正在检测安装渠道...';
  const pmCommand =
    updateCheck?.packageManagerCommand ?? info?.packageManagerCommand ?? null;
  const mechanism = describeChannelMechanism(currentChannel);

  const handleCopyCommand = async (cmd: string) => {
    try {
      await navigator.clipboard.writeText(cmd);
      setCopiedCmd(true);
      window.setTimeout(() => setCopiedCmd(false), 1800);
    } catch {
      // ignore clipboard errors
    }
  };

  const handlePrimaryUpgrade = async () => {
    if (currentChannel === 'dev') {
      await openExternalUrl(
        updateCheck?.releaseUrl ??
          info?.releasesUrl ??
          'https://github.com/zcc0030/XiZiTerm/releases'
      );
      return;
    }
    await installUpdate();
  };

  return (
    <div className="space-y-4 text-xs">
      {/* Current Version & Detected Channel Card */}
      <div className="rounded-xl border border-theme-border bg-theme-elevated/70 p-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="space-y-1.5">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-sm font-semibold text-theme-primary">
                当前运行版本：v{info?.version ?? updateCheck?.currentVersion ?? '...'}
              </span>
              <Badge variant={mechanism.badgeVariant}>
                渠道：{channelLabel}
              </Badge>
            </div>
            <div className="text-[11px] text-theme-muted">
              运行平台：{formatPlatform(info?.os, info?.arch)}
              {lastCheckedAt
                ? ` · 上次检查：${formatDateTime(lastCheckedAt)}`
                : ''}
            </div>
          </div>

          <Button
            type="button"
            size="sm"
            variant="secondary"
            disabled={checkingUpdate || installingUpdate}
            onClick={() => void checkForUpdates()}
          >
            {checkingUpdate ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin text-theme-accent" />
            ) : (
              <RefreshCw className="h-3.5 w-3.5 text-theme-accent" />
            )}
            {checkingUpdate ? '正在检查...' : '检查新版本'}
          </Button>
        </div>

        <div className="mt-3 rounded-lg border border-theme-border/80 bg-theme-base/65 p-2.5 text-[11px] leading-relaxed text-theme-muted">
          <div className="flex items-start gap-2">
            <PackageCheck className="mt-0.5 h-3.5 w-3.5 shrink-0 text-theme-accent" />
            <div className="min-w-0 flex-1 space-y-1.5">
              <p>{mechanism.summary}</p>
              {pmCommand && (
                <div className="flex items-center justify-between gap-2 rounded border border-theme-border bg-theme-elevated px-2.5 py-1 font-mono text-[11px] text-theme-primary">
                  <span className="truncate">{pmCommand}</span>
                  <button
                    type="button"
                    onClick={() => void handleCopyCommand(pmCommand)}
                    className="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[10px] text-theme-muted hover:bg-theme-hover hover:text-theme-accent"
                    title="复制包管理器升级命令"
                  >
                    {copiedCmd ? (
                      <>
                        <Check className="h-3 w-3 text-theme-online" />
                        已复制
                      </>
                    ) : (
                      <>
                        <Copy className="h-3 w-3" />
                        复制命令
                      </>
                    )}
                  </button>
                </div>
              )}
            </div>
          </div>
        </div>
      </div>

      {/* Error State */}
      {updateError && (
        <div className="rounded-xl border border-theme-error/45 bg-theme-error-soft p-3.5 text-theme-error">
          <div className="flex items-start gap-2">
            <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
            <div className="min-w-0 flex-1 space-y-2">
              <div className="font-medium leading-relaxed">{updateError}</div>
              <div className="flex flex-wrap gap-2">
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  disabled={checkingUpdate || installingUpdate}
                  onClick={() => void checkForUpdates()}
                >
                  <RefreshCw className="h-3.5 w-3.5" />
                  重新检测
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  onClick={() =>
                    void openExternalUrl(
                      updateCheck?.releaseUrl ??
                        info?.releasesUrl ??
                        'https://github.com/zcc0030/XiZiTerm/releases'
                    )
                  }
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                  打开 GitHub Releases 页面
                </Button>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Checking Initial Skeleton */}
      {checkingUpdate && !updateCheck && (
        <div className="flex items-center justify-center gap-2 rounded-xl border border-theme-border bg-theme-input py-8 text-theme-muted">
          <Loader2 className="h-4 w-4 animate-spin text-theme-accent" />
          <span>正在连接 GitHub 查询最新发布版本...</span>
        </div>
      )}

      {/* Already Up-to-date State */}
      {updateCheck && !updateCheck.hasUpdate && !installingUpdate && (
        <div className="rounded-xl border border-theme-online/40 bg-theme-online-soft/45 p-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2.5">
              <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-theme-online/35 bg-theme-online-soft text-theme-online">
                <CheckCircle2 className="h-5 w-5" />
              </div>
              <div>
                <div className="text-sm font-semibold text-theme-primary">
                  当前已是最新版本 (v{updateCheck.currentVersion})
                </div>
                <div className="mt-0.5 text-[11px] text-theme-muted">
                  远端最新发布版本：v{updateCheck.latestVersion}
                  {updateCheck.publishedAt
                    ? ` · 发布于 ${formatDateTime(updateCheck.publishedAt)}`
                    : ''}
                </div>
              </div>
            </div>

            <Button
              type="button"
              size="sm"
              variant="secondary"
              onClick={() => void openExternalUrl(updateCheck.releaseUrl)}
            >
              <ExternalLink className="h-3.5 w-3.5" />
              查看发行日志
            </Button>
          </div>
        </div>
      )}

      {/* New Update Available Card */}
      {updateCheck && updateCheck.hasUpdate && (
        <div className="space-y-3 rounded-xl border border-theme-accent/45 bg-theme-accent-soft/25 p-4">
          <div className="flex flex-wrap items-start justify-between gap-2">
            <div className="space-y-1">
              <div className="flex flex-wrap items-center gap-2">
                <Sparkles className="h-4 w-4 text-theme-accent" />
                <span className="text-sm font-bold text-theme-primary">
                  发现新版本 v{updateCheck.latestVersion}
                </span>
                <Badge variant="cyan">
                  v{updateCheck.currentVersion} → v{updateCheck.latestVersion}
                </Badge>
              </div>
              <div className="text-[11px] text-theme-muted">
                {updateCheck.releaseTitle}
                {updateCheck.publishedAt
                  ? ` · 发布于 ${formatDateTime(updateCheck.publishedAt)}`
                  : ''}
              </div>
            </div>

            {updateCheck.assetName &&
              updateCheck.updateStrategy === 'github-download' && (
                <div className="text-right font-mono text-[11px] text-theme-muted">
                  <div>{updateCheck.assetName}</div>
                  <div>
                    {formatBytes(updateCheck.assetSize)}
                    {updateCheck.assetSha256
                      ? ` · SHA256:${updateCheck.assetSha256.slice(0, 10)}…`
                      : ''}
                  </div>
                </div>
              )}
          </div>

          {updateCheck.releaseNotes.trim() && (
            <div className="space-y-1">
              <div className="text-[11px] font-medium text-theme-muted">
                版本更新内容：
              </div>
              <pre className="max-h-44 overflow-y-auto whitespace-pre-wrap rounded-lg border border-theme-border bg-theme-base/85 p-3 font-sans text-xs leading-relaxed text-theme-primary">
                {updateCheck.releaseNotes.trim()}
              </pre>
            </div>
          )}

          {/* Live Upgrade Progress Bar */}
          {(installingUpdate ||
            (updateProgress && updateProgress.phase !== 'error')) &&
            updateProgress && (
              <div className="space-y-2 rounded-lg border border-theme-accent/40 bg-theme-base/90 p-3">
                <div className="flex items-center justify-between gap-2 text-[11px]">
                  <span className="flex items-center gap-1.5 font-medium text-theme-accent">
                    <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin" />
                    <span>{updateProgress.message}</span>
                  </span>
                  <span className="shrink-0 font-mono text-theme-muted">
                    {updateProgress.downloadedBytes != null &&
                    updateProgress.totalBytes
                      ? `${formatBytes(updateProgress.downloadedBytes)} / ${formatBytes(
                          updateProgress.totalBytes
                        )}`
                      : updateProgress.percent != null
                        ? `${Math.round(updateProgress.percent)}%`
                        : ''}
                  </span>
                </div>
                <div className="h-2 w-full overflow-hidden rounded-full bg-theme-elevated">
                  <div
                    className="h-full rounded-full bg-theme-accent transition-all duration-150"
                    style={{
                      width: `${Math.min(
                        100,
                        Math.max(6, updateProgress.percent ?? 18)
                      )}%`,
                    }}
                  />
                </div>
              </div>
            )}

          <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
            <Button
              type="button"
              variant="secondary"
              size="sm"
              disabled={installingUpdate}
              onClick={() => void openExternalUrl(updateCheck.releaseUrl)}
            >
              <ExternalLink className="h-3.5 w-3.5" />
              在浏览器查看 Release
            </Button>

            <Button
              type="button"
              disabled={installingUpdate}
              onClick={() => void handlePrimaryUpgrade()}
            >
              {installingUpdate ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : currentChannel === 'scoop' ||
                currentChannel === 'homebrew' ? (
                <ArrowUpCircle className="h-4 w-4" />
              ) : (
                <Download className="h-4 w-4" />
              )}
              {installingUpdate
                ? '正在执行自动升级...'
                : mechanism.primaryButtonLabel}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

interface AboutSoftwareSectionProps {
  onSwitchToUpdateTab?: () => void;
}

export function AboutSoftwareSection({
  onSwitchToUpdateTab,
}: AboutSoftwareSectionProps) {
  const info = useAppInfoStore((s) => s.info);
  const updateCheck = useAppInfoStore((s) => s.updateCheck);
  const loadInfo = useAppInfoStore((s) => s.loadInfo);
  const openExternalUrl = useAppInfoStore((s) => s.openExternalUrl);
  const vaultStatus = useVaultStore((s) => s.status);

  const [copiedField, setCopiedField] = React.useState<string | null>(null);

  React.useEffect(() => {
    void loadInfo();
  }, [loadInfo]);

  const copyText = async (key: string, value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      setCopiedField(key);
      window.setTimeout(() => setCopiedField(null), 1600);
    } catch {
      // ignore
    }
  };

  const repoUrl = info?.repoUrl ?? 'https://github.com/zcc0030/XiZiTerm';
  const releasesUrl =
    info?.releasesUrl ?? 'https://github.com/zcc0030/XiZiTerm/releases';

  return (
    <div className="space-y-4 text-xs">
      {/* Hero Brand Card */}
      <div className="flex flex-wrap items-center justify-between gap-4 rounded-xl border border-theme-border bg-theme-elevated/75 p-4">
        <div className="flex items-center gap-3.5">
          <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-2xl border border-theme-accent/40 bg-theme-accent-soft text-theme-accent">
            <Terminal className="h-6 w-6" />
          </div>
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <h3 className="text-base font-bold tracking-tight text-theme-primary">
                {info?.appName ?? 'XiZiTerm'}
              </h3>
              <Badge variant="cyan" className="font-mono text-[11px]">
                v{info?.version ?? '...'}
              </Badge>
              <Badge variant="default">MIT 开源许可</Badge>
              {updateCheck?.hasUpdate && (
                <Badge variant="emerald">
                  可升级至 v{updateCheck.latestVersion}
                </Badge>
              )}
            </div>
            <p className="mt-1 text-[11px] leading-relaxed text-theme-muted">
              自托管 · 零知识端到端加密 (Zero-Knowledge E2EE) 跨平台 SSH 终端、本地 PTY 终端与 SFTP 管理工具
            </p>
          </div>
        </div>

        {onSwitchToUpdateTab && (
          <Button
            type="button"
            size="sm"
            variant={updateCheck?.hasUpdate ? 'default' : 'secondary'}
            onClick={onSwitchToUpdateTab}
          >
            <ArrowUpCircle className="h-3.5 w-3.5" />
            {updateCheck?.hasUpdate
              ? `升级至 v${updateCheck.latestVersion}`
              : '检查软件更新'}
          </Button>
        )}
      </div>

      {/* System & Security Specs Grid */}
      <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
        <div className="rounded-lg border border-theme-border bg-theme-input p-3">
          <div className="text-[11px] text-theme-muted">系统平台与架构</div>
          <div className="mt-1 font-medium text-theme-primary">
            {formatPlatform(info?.os, info?.arch)}
          </div>
        </div>
        <div className="rounded-lg border border-theme-border bg-theme-input p-3">
          <div className="text-[11px] text-theme-muted">当前安装渠道</div>
          <div className="mt-1 font-medium text-theme-primary">
            {info?.installChannelLabel ?? '检测中...'}
          </div>
        </div>
        <div className="rounded-lg border border-theme-border bg-theme-input p-3">
          <div className="flex items-center gap-1 text-[11px] text-theme-online">
            <ShieldCheck className="h-3.5 w-3.5" />
            <span>零知识加密架构</span>
          </div>
          <div className="mt-1 font-mono text-[11px] text-theme-primary">
            {vaultStatus?.kdfAlgorithm ?? 'PBKDF2-HMAC-SHA512'} (
            {(vaultStatus?.kdfIterations ?? 600000).toLocaleString()} 次) +
            AES-256-GCM
          </div>
        </div>
        <div className="rounded-lg border border-theme-border bg-theme-input p-3">
          <div className="text-[11px] text-theme-muted">核心运行引擎</div>
          <div className="mt-1 font-mono text-[11px] text-theme-primary">
            Tauri v2 · Rust · React 18 · xterm.js · russh
          </div>
        </div>
      </div>

      {/* Local Paths Info */}
      <div className="space-y-2 rounded-lg border border-theme-border bg-theme-input p-3 text-[11px]">
        {info?.exePath && (
          <div className="flex items-center justify-between gap-2">
            <div className="min-w-0 flex-1">
              <span className="text-theme-muted">程序运行路径：</span>
              <span
                className="block truncate font-mono text-theme-primary"
                title={info.exePath}
              >
                {info.exePath}
              </span>
            </div>
            <button
              type="button"
              onClick={() => void copyText('exe', info.exePath)}
              className="inline-flex shrink-0 items-center gap-1 rounded border border-theme-border bg-theme-elevated px-2 py-1 text-[10px] text-theme-muted hover:border-theme-accent/50 hover:text-theme-accent"
            >
              {copiedField === 'exe' ? (
                <>
                  <Check className="h-3 w-3 text-theme-online" />
                  已复制
                </>
              ) : (
                <>
                  <Copy className="h-3 w-3" />
                  复制
                </>
              )}
            </button>
          </div>
        )}

        {vaultStatus?.vaultDir && (
          <div className="flex items-center justify-between gap-2 border-t border-theme-border/70 pt-2">
            <div className="min-w-0 flex-1">
              <span className="text-theme-muted">本地加密保险库目录：</span>
              <span
                className="block truncate font-mono text-theme-primary"
                title={vaultStatus.vaultDir}
              >
                {vaultStatus.vaultDir}
              </span>
            </div>
            <button
              type="button"
              onClick={() => void copyText('vault', vaultStatus.vaultDir)}
              className="inline-flex shrink-0 items-center gap-1 rounded border border-theme-border bg-theme-elevated px-2 py-1 text-[10px] text-theme-muted hover:border-theme-accent/50 hover:text-theme-accent"
            >
              {copiedField === 'vault' ? (
                <>
                  <Check className="h-3 w-3 text-theme-online" />
                  已复制
                </>
              ) : (
                <>
                  <Copy className="h-3 w-3" />
                  复制
                </>
              )}
            </button>
          </div>
        )}
      </div>

      {/* Links */}
      <div className="flex flex-wrap items-center gap-2 pt-1">
        <Button
          type="button"
          size="sm"
          variant="secondary"
          onClick={() => void openExternalUrl(repoUrl)}
        >
          <ExternalLink className="h-3.5 w-3.5" />
          GitHub 开源主页
        </Button>
        <Button
          type="button"
          size="sm"
          variant="secondary"
          onClick={() => void openExternalUrl(releasesUrl)}
        >
          <ExternalLink className="h-3.5 w-3.5" />
          全部发行版本与日志
        </Button>
        <Button
          type="button"
          size="sm"
          variant="secondary"
          onClick={() => void openExternalUrl(`${repoUrl}/issues`)}
        >
          <ExternalLink className="h-3.5 w-3.5" />
          问题反馈 (Issues)
        </Button>
      </div>
    </div>
  );
}

interface StandaloneAboutUpdateDialogProps {
  open: boolean;
  initialTab?: 'update' | 'about';
  onClose: () => void;
}

export function StandaloneAboutUpdateDialog({
  open,
  initialTab = 'update',
  onClose,
}: StandaloneAboutUpdateDialogProps) {
  const [tab, setTab] = React.useState<'update' | 'about'>(initialTab);
  const updateCheck = useAppInfoStore((s) => s.updateCheck);

  React.useEffect(() => {
    if (open) {
      setTab(initialTab);
    }
  }, [open, initialTab]);

  return (
    <ModalDialog
      open={open}
      onClose={onClose}
      title="软件版本升级与关于 XiZiTerm"
      description="自动识别 Scoop / Homebrew 包管理器或 GitHub 独立发行版并完成一键升级"
      className="max-w-2xl"
    >
      <div className="space-y-4">
        <div className="grid grid-cols-2 gap-1 rounded-lg border border-theme-border bg-theme-input p-1 text-xs">
          <button
            type="button"
            onClick={() => setTab('update')}
            className={`inline-flex items-center justify-center gap-1.5 rounded-md py-1.5 font-medium transition-colors ${
              tab === 'update'
                ? 'bg-theme-accent-soft text-theme-accent'
                : 'text-theme-muted hover:text-theme-primary'
            }`}
          >
            <ArrowUpCircle className="h-3.5 w-3.5" />
            <span>软件升级</span>
            {updateCheck?.hasUpdate && (
              <span className="rounded-full bg-theme-online px-1.5 py-0.5 text-[10px] font-semibold leading-none text-black">
                NEW
              </span>
            )}
          </button>
          <button
            type="button"
            onClick={() => setTab('about')}
            className={`inline-flex items-center justify-center gap-1.5 rounded-md py-1.5 font-medium transition-colors ${
              tab === 'about'
                ? 'bg-theme-accent-soft text-theme-accent'
                : 'text-theme-muted hover:text-theme-primary'
            }`}
          >
            <Info className="h-3.5 w-3.5" />
            <span>关于本软件</span>
          </button>
        </div>

        {tab === 'update' ? (
          <SoftwareUpdateSection />
        ) : (
          <AboutSoftwareSection onSwitchToUpdateTab={() => setTab('update')} />
        )}

        <div className="flex justify-end border-t border-theme-border pt-3">
          <Button type="button" variant="secondary" onClick={onClose}>
            关闭
          </Button>
        </div>
      </div>
    </ModalDialog>
  );
}
