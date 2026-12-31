import * as React from 'react';
import {
  ArrowLeft,
  Check,
  Cloud,
  CloudDownload,
  Eye,
  EyeOff,
  FolderOpen,
  HardDrive,
  HelpCircle,
  KeyRound,
  Loader2,
  Lock,
  LogOut,
  Pencil,
  Plus,
  ShieldCheck,
  Terminal,
  Trash2,
  User,
  Users,
} from 'lucide-react';
import type {
  DetectedCloudFolder,
  SyncProviderType,
  VaultAccountInfo,
} from '@xiziterm/shared';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Badge } from '@/components/ui/badge';
import { useVaultStore } from '@/stores/vault.store';
import { FALLBACK_APP_VERSION, useAppInfoStore } from '@/stores/app.store';
import { ThemeDropdown } from '@/features/theme/ThemeSwitcher';
import { StandaloneAboutUpdateDialog } from '@/features/settings/AboutAndUpdatePanel';

type ScreenView = 'unlock' | 'accounts' | 'create-local' | 'restore-cloud';

const WEBDAV_PRESETS = [
  {
    id: 'jianguoyun',
    label: '坚果云',
    url: 'https://dav.jianguoyun.com/dav/',
    hint: '坚果云请填写「第三方应用管理」中生成的专用应用密码（非网页登录密码）。',
  },
  {
    id: 'alist',
    label: 'Alist',
    url: 'http://127.0.0.1:5244/dav/',
    hint: 'Alist 地址末尾需带 /dav/，并确保账号开启了 WebDAV 权限。',
  },
  {
    id: 'nextcloud',
    label: 'Nextcloud',
    url: 'https://cloud.example.com/remote.php/dav/files/username/',
    hint: '请将域名与 username 替换为你的 Nextcloud 实际账号。',
  },
  {
    id: 'nas',
    label: '群晖 / 飞牛 NAS',
    url: 'http://192.168.1.100:5005/',
    hint: 'NAS 同步目录请填写「/共享文件夹名/XiZiTerm」，可点击右侧「测试目录」自动探测共享文件夹。',
  },
] as const;

function getPasswordStrength(pw: string): {
  label: string;
  color: string;
  width: string;
} {
  if (!pw) return { label: '', color: 'bg-theme-border', width: 'w-0' };
  let score = 0;
  if (pw.length >= 8) score++;
  if (pw.length >= 12) score++;
  if (/[A-Z]/.test(pw) && /[a-z]/.test(pw)) score++;
  if (/\d/.test(pw)) score++;
  if (/[^A-Za-z0-9]/.test(pw)) score++;

  if (score <= 1) return { label: '弱', color: 'bg-theme-error', width: 'w-1/4' };
  if (score <= 2) return { label: '一般', color: 'bg-theme-warn', width: 'w-2/4' };
  if (score <= 3) return { label: '较强', color: 'bg-theme-accent', width: 'w-3/4' };
  return { label: '极强', color: 'bg-theme-online', width: 'w-full' };
}

function formatLastUsed(ms: number): string {
  if (!ms) return '';
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getMonth() + 1}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(
    d.getMinutes()
  )}`;
}

function renderAccountSyncBadge(acc: VaultAccountInfo) {
  if (!acc.syncEnabled) {
    return <Badge variant="default">本地独立账户</Badge>;
  }
  if ((acc.syncTargetCount ?? 0) > 1) {
    return (
      <Badge variant="emerald">
        {acc.syncTargetCount} 端冗余同步
        {acc.syncUsername ? ` · ${acc.syncUsername}` : ''}
      </Badge>
    );
  }
  if (acc.syncProvider === 'webdav') {
    return (
      <Badge variant="emerald">
        WebDAV 同步{acc.syncUsername ? ` · ${acc.syncUsername}` : ''}
      </Badge>
    );
  }
  if (acc.syncProvider === 'gitee-gist') {
    return (
      <Badge variant="emerald">
        Gitee 云同步{acc.syncUsername ? ` · ${acc.syncUsername}` : ''}
      </Badge>
    );
  }
  if (acc.syncProvider === 'github-gist') {
    return (
      <Badge variant="cyan">
        GitHub 云同步{acc.syncUsername ? ` · ${acc.syncUsername}` : ''}
      </Badge>
    );
  }
  if (acc.syncProvider === 'local-dir') {
    return (
      <Badge variant="emerald">
        云盘目录同步{acc.syncUsername ? ` · ${acc.syncUsername}` : ''}
      </Badge>
    );
  }
  return (
    <Badge variant="cyan">
      VPS 云同步{acc.syncUsername ? ` · ${acc.syncUsername}` : ''}
    </Badge>
  );
}

export function VaultLockScreen() {
  const status = useVaultStore((s) => s.status);
  const lockScreenIntent = useVaultStore((s) => s.lockScreenIntent);
  const setLockScreenIntent = useVaultStore((s) => s.setLockScreenIntent);
  const initializeVault = useVaultStore((s) => s.initializeVault);
  const unlockVault = useVaultStore((s) => s.unlockVault);
  const restoreVaultFromCloud = useVaultStore((s) => s.restoreVaultFromCloud);
  const selectAccount = useVaultStore((s) => s.selectAccount);
  const renameAccount = useVaultStore((s) => s.renameAccount);
  const deleteAccount = useVaultStore((s) => s.deleteAccount);
  const appInfo = useAppInfoStore((s) => s.info);
  const updateCheck = useAppInfoStore((s) => s.updateCheck);
  const versionText = appInfo?.version ?? FALLBACK_APP_VERSION;
  const hasNewUpdate = Boolean(updateCheck?.hasUpdate);
  const [aboutModalOpen, setAboutModalOpen] = React.useState(false);
  const [aboutModalTab, setAboutModalTab] = React.useState<'update' | 'about'>(
    'about'
  );

  const accounts = status?.accounts ?? [];
  const hasAccounts = accounts.length > 0;
  const activeAccount = React.useMemo(
    () =>
      accounts.find((a) => a.id === status?.activeAccountId) ?? null,
    [accounts, status?.activeAccountId]
  );

  const resolveInitialView = React.useCallback((): ScreenView => {
    if (lockScreenIntent) {
      if (lockScreenIntent === 'unlock' && activeAccount) return 'unlock';
      if (lockScreenIntent === 'accounts' && hasAccounts) return 'accounts';
      if (lockScreenIntent === 'create-local') return 'create-local';
      if (lockScreenIntent === 'restore-cloud') return 'restore-cloud';
    }
    if (!hasAccounts) return 'create-local';
    if (activeAccount) return 'unlock';
    return 'accounts';
  }, [lockScreenIntent, activeAccount, hasAccounts]);

  const [view, setView] = React.useState<ScreenView>(resolveInitialView);

  React.useEffect(() => {
    setView(resolveInitialView());
  }, [resolveInitialView]);

  // Shared form fields
  const [accountName, setAccountName] = React.useState('');
  const [password, setPassword] = React.useState('');
  const [confirmPassword, setConfirmPassword] = React.useState('');
  const [showPassword, setShowPassword] = React.useState(false);

  // Cloud restore state
  const [restoreProvider, setRestoreProvider] =
    React.useState<SyncProviderType>('webdav');
  const [webdavPreset, setWebdavPreset] = React.useState<string>('jianguoyun');
  const [serverUrl, setServerUrl] = React.useState('http://127.0.0.1:8787');
  const [webdavUrl, setWebdavUrl] = React.useState(
    'https://dav.jianguoyun.com/dav/'
  );
  const [webdavDir, setWebdavDir] = React.useState('/XiZiTerm');
  const [restoreAuthMode, setRestoreAuthMode] = React.useState<
    'password' | 'token'
  >('password');
  const [vpsUsername, setVpsUsername] = React.useState('');
  const [vpsPassword, setVpsPassword] = React.useState('');
  const [vpsToken, setVpsToken] = React.useState('');
  const [testingWebdav, setTestingWebdav] = React.useState(false);
  const [webdavTestHint, setWebdavTestHint] = React.useState<string | null>(
    null
  );
  const [detectedShares, setDetectedShares] = React.useState<string[]>([]);
  const [restoreGistId, setRestoreGistId] = React.useState('');
  const [restoreProxyUrl, setRestoreProxyUrl] = React.useState('');
  const [restoreLocalDir, setRestoreLocalDir] = React.useState('');
  const [detectedCloudDirs, setDetectedCloudDirs] = React.useState<
    DetectedCloudFolder[]
  >([]);

  React.useEffect(() => {
    if (view === 'restore-cloud' && restoreProvider === 'local-dir') {
      void window.xiziterm.sync.detectLocalCloudDirs().then((res) => {
        if (res.ok && res.data) {
          setDetectedCloudDirs(res.data);
        }
      });
    }
  }, [view, restoreProvider]);

  // Account management state (inline rename & inline delete confirmation)
  const [renamingId, setRenamingId] = React.useState<string | null>(null);
  const [renameDraft, setRenameDraft] = React.useState('');
  const [confirmDeleteId, setConfirmDeleteId] = React.useState<string | null>(
    null
  );

  const [submitting, setSubmitting] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);

  const switchView = (next: ScreenView) => {
    setError(null);
    setWebdavTestHint(null);
    setDetectedShares([]);
    setPassword('');
    setConfirmPassword('');
    setRenamingId(null);
    setConfirmDeleteId(null);
    if (next === 'create-local') {
      setAccountName(accounts.length === 0 ? '默认账户' : '');
    } else if (next === 'restore-cloud') {
      setAccountName('');
    }
    setLockScreenIntent(next);
    setView(next);
  };

  const duplicateNameConflict = React.useMemo(() => {
    const trimmed = accountName.trim().toLowerCase();
    if (!trimmed) return null;
    return (
      accounts.find((a) => a.name.trim().toLowerCase() === trimmed)?.name ??
      null
    );
  }, [accountName, accounts]);

  const strength = getPasswordStrength(password);

  const handleTestRestoreWebdav = async (dirOverride?: string) => {
    if (!webdavUrl.trim() || !vpsUsername.trim() || !vpsPassword) {
      setError('请先填写 WebDAV 地址、账号与应用密码再测试目录');
      return;
    }
    setTestingWebdav(true);
    setError(null);
    setWebdavTestHint(null);
    try {
      const res = await window.xiziterm.sync.testWebdav({
        serverUrl: webdavUrl.trim(),
        username: vpsUsername.trim(),
        password: vpsPassword,
        remoteDir: dirOverride ?? webdavDir,
      });
      if (!res.ok || !res.data) {
        setError(res.error ?? '连接 WebDAV 失败');
        return;
      }
      setDetectedShares(res.data.availableShares ?? []);
      if (res.data.hasVaultFile) {
        setWebdavTestHint(
          `已找到云端加密保险库文件 (${dirOverride ?? webdavDir})，输入下方主密码即可恢复！`
        );
      } else {
        setWebdavTestHint(res.data.message);
      }
    } finally {
      setTestingWebdav(false);
    }
  };

  const handleTestRestoreGist = async () => {
    if (restoreProvider !== 'gitee-gist' && restoreProvider !== 'github-gist') {
      return;
    }
    if (!vpsToken.trim()) {
      setError('请先输入私人令牌 (PAT)');
      return;
    }
    setTestingWebdav(true);
    setError(null);
    setWebdavTestHint(null);
    try {
      const res = await window.xiziterm.sync.testGist({
        provider: restoreProvider,
        token: vpsToken.trim(),
        gistId: restoreGistId.trim() || undefined,
        proxyUrl:
          restoreProvider === 'github-gist'
            ? restoreProxyUrl.trim() || undefined
            : undefined,
      });
      if (!res.ok || !res.data) {
        setError(res.error ?? '检测 Gist 备份失败');
        return;
      }
      if (res.data.gistId && !restoreGistId.trim()) {
        setRestoreGistId(res.data.gistId);
      }
      setWebdavTestHint(res.data.message);
    } finally {
      setTestingWebdav(false);
    }
  };

  const handleTestRestoreLocalDir = async (dirOverride?: string) => {
    const target = (dirOverride ?? restoreLocalDir).trim();
    if (!target) {
      setError('请先选择或输入本地云盘同步目录');
      return;
    }
    setTestingWebdav(true);
    setError(null);
    setWebdavTestHint(null);
    try {
      const res = await window.xiziterm.sync.testLocalDir(target);
      if (!res.ok || !res.data) {
        setError(res.error ?? '检测本地同步目录失败');
        return;
      }
      setWebdavTestHint(`${res.data.detectedProviderLabel} · ${res.data.message}`);
    } finally {
      setTestingWebdav(false);
    }
  };

  const handleSubmitForm = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);

    if (view === 'restore-cloud') {
      if (duplicateNameConflict) {
        setError(
          `本机已存在同名账户「${duplicateNameConflict}」，请修改「本机账户名称」以便区分`
        );
        return;
      }
      if (!password) {
        setError('请输入云端保险库的主密码（Master Password）');
        return;
      }
      setSubmitting(true);
      try {
        const customName = accountName.trim() || undefined;
        const res =
          restoreProvider === 'gitee-gist' || restoreProvider === 'github-gist'
            ? await restoreVaultFromCloud({
                accountName: customName,
                provider: restoreProvider,
                serverUrl: '',
                mode: 'token',
                token: vpsToken.trim(),
                gistId: restoreGistId.trim() || undefined,
                proxyUrl:
                  restoreProvider === 'github-gist'
                    ? restoreProxyUrl.trim() || undefined
                    : undefined,
                masterPassword: password,
              })
            : restoreProvider === 'local-dir'
              ? await restoreVaultFromCloud({
                  accountName: customName,
                  provider: 'local-dir',
                  serverUrl: restoreLocalDir.trim(),
                  localDir: restoreLocalDir.trim(),
                  mode: 'token',
                  masterPassword: password,
                })
              : restoreProvider === 'webdav'
                ? await restoreVaultFromCloud({
                    accountName: customName,
                    provider: 'webdav',
                    serverUrl: webdavUrl,
                    webdavRemoteDir: webdavDir,
                    mode: 'password',
                    username: vpsUsername,
                    password: vpsPassword,
                    masterPassword: password,
                  })
                : await restoreVaultFromCloud({
                    accountName: customName,
                    provider: 'self-hosted',
                    serverUrl,
                    mode: restoreAuthMode,
                    username:
                      restoreAuthMode === 'password' ? vpsUsername : undefined,
                    password:
                      restoreAuthMode === 'password' ? vpsPassword : undefined,
                    token: restoreAuthMode === 'token' ? vpsToken : undefined,
                    masterPassword: password,
                  });
        if (!res.ok) {
          setError(res.error ?? '云端恢复失败');
        }
      } finally {
        setSubmitting(false);
      }
      return;
    }

    if (view === 'create-local') {
      const trimmedName = accountName.trim();
      if (!trimmedName) {
        setError('请输入账户名称（例如：个人主机 / 工作环境 / 账户 A）');
        return;
      }
      if (duplicateNameConflict) {
        setError(
          `本机已存在同名账户「${duplicateNameConflict}」，请换一个账户名称以便区分`
        );
        return;
      }
      if (password.length < 6) {
        setError('主密码长度至少为 6 位');
        return;
      }
      if (password !== confirmPassword) {
        setError('两次输入的主密码不一致');
        return;
      }
      setSubmitting(true);
      try {
        const res = await initializeVault(password, trimmedName);
        if (!res.ok) {
          setError(res.error ?? '创建本地账户失败');
        } else {
          setPassword('');
          setConfirmPassword('');
        }
      } finally {
        setSubmitting(false);
      }
      return;
    }

    // view === 'unlock'
    if (!activeAccount) {
      switchView('accounts');
      return;
    }
    if (!password) {
      setError('请输入该账户的主密码');
      return;
    }
    setSubmitting(true);
    try {
      const res = await unlockVault(password, activeAccount.id);
      if (!res.ok) {
        setError(res.error ?? '解锁失败');
      } else {
        setPassword('');
      }
    } finally {
      setSubmitting(false);
    }
  };

  const handleChooseAccountToUnlock = async (acc: VaultAccountInfo) => {
    setError(null);
    setPassword('');
    await selectAccount(acc.id);
    setView('unlock');
  };

  const handleSaveRename = async (accountId: string) => {
    const trimmed = renameDraft.trim();
    if (!trimmed) {
      setError('账户名称不能为空');
      return;
    }
    setError(null);
    const res = await renameAccount(accountId, trimmed);
    if (!res.ok) {
      setError(res.error ?? '重命名失败');
      return;
    }
    setRenamingId(null);
    setRenameDraft('');
  };

  const handleConfirmDeleteAccount = async (accountId: string) => {
    setError(null);
    setSubmitting(true);
    try {
      const res = await deleteAccount(accountId);
      if (!res.ok) {
        setError(res.error ?? '移除账户失败');
        return;
      }
      setConfirmDeleteId(null);
    } finally {
      setSubmitting(false);
    }
  };

  const activePresetHint = WEBDAV_PRESETS.find(
    (p) => p.id === webdavPreset
  )?.hint;

  return (
    <div className="relative flex h-full w-full items-center justify-center overflow-y-auto bg-theme-base p-6 text-theme-primary">
      {/* Top-right Version Pill & Theme Switcher */}
      <div className="absolute right-5 top-4 z-20 flex items-center gap-2">
        <button
          type="button"
          onClick={() => {
            setAboutModalTab(hasNewUpdate ? 'update' : 'about');
            setAboutModalOpen(true);
          }}
          title="查看关于本软件与检查版本更新"
          className={`inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 font-mono text-xs font-medium transition-colors ${
            hasNewUpdate
              ? 'border-theme-online/55 bg-theme-online-soft text-theme-online hover:opacity-90'
              : 'border-theme-border bg-theme-sidebar/90 text-theme-muted hover:border-theme-accent/55 hover:text-theme-accent'
          }`}
        >
          <span>v{versionText}</span>
          {hasNewUpdate ? (
            <span className="rounded bg-theme-online px-1.5 py-0.5 font-sans text-[10px] font-semibold leading-none text-black">
              可升级 v{updateCheck?.latestVersion}
            </span>
          ) : (
            <span className="font-sans text-[11px]">关于 / 升级</span>
          )}
        </button>
        <ThemeDropdown />
      </div>

      {/* Ambient theme glow */}
      <div className="pointer-events-none absolute -top-32 left-1/2 h-96 w-96 -translate-x-1/2 transform-gpu rounded-full bg-theme-accent/10 blur-3xl" />
      <div className="pointer-events-none absolute -bottom-32 right-1/4 h-80 w-80 transform-gpu rounded-full bg-theme-online/10 blur-3xl" />

      <div
        style={{ boxShadow: 'var(--panel-shadow)' }}
        className="relative z-10 my-auto w-full max-w-lg rounded-2xl border border-theme-border bg-theme-sidebar p-7"
      >
        {/* Back button when adding a 2nd+ account */}
        {hasAccounts &&
          (view === 'create-local' || view === 'restore-cloud') && (
            <div className="mb-3">
              <button
                type="button"
                onClick={() => switchView('accounts')}
                className="inline-flex items-center gap-1.5 rounded-md border border-theme-border bg-theme-elevated/70 px-2.5 py-1 text-xs text-theme-muted transition-colors hover:border-theme-accent/50 hover:text-theme-primary"
              >
                <ArrowLeft className="h-3.5 w-3.5" />
                返回本机已有账户列表 ({accounts.length})
              </button>
            </div>
          )}

        {/* Header */}
        <div className="mb-5 flex flex-col items-center text-center">
          <div className="mb-3 flex h-14 w-14 items-center justify-center rounded-2xl border border-theme-accent/35 bg-theme-accent-soft text-theme-accent">
            {view === 'restore-cloud' ? (
              <CloudDownload className="h-7 w-7" />
            ) : view === 'accounts' ? (
              <Users className="h-7 w-7" />
            ) : view === 'create-local' ? (
              <ShieldCheck className="h-7 w-7" />
            ) : (
              <Lock className="h-7 w-7" />
            )}
          </div>
          <div className="flex items-center gap-2">
            <Terminal className="h-5 w-5 text-theme-accent" />
            <h1 className="text-xl font-bold tracking-tight text-theme-primary">
              XiZiTerm
            </h1>
            <button
              type="button"
              onClick={() => {
                setAboutModalTab(hasNewUpdate ? 'update' : 'about');
                setAboutModalOpen(true);
              }}
              title="点击查看软件版本信息或检查升级"
              className={`inline-flex items-center gap-1 rounded-md border px-2 py-0.5 font-mono text-xs font-semibold transition-colors ${
                hasNewUpdate
                  ? 'border-theme-online/55 bg-theme-online-soft text-theme-online'
                  : 'border-theme-accent/40 bg-theme-accent-soft text-theme-accent hover:border-theme-accent'
              }`}
            >
              <span>v{versionText}</span>
              {hasNewUpdate && (
                <span className="h-1.5 w-1.5 rounded-full bg-theme-online animate-pulse" />
              )}
            </button>
          </div>
          <p className="mt-1.5 text-xs text-theme-muted">
            {view === 'accounts'
              ? `本机已保存 ${accounts.length} 个独立加密账户，可随时切换解锁、新建或从云端恢复新账户`
              : view === 'restore-cloud'
                ? '连接 WebDAV 网盘或自托管 VPS，拉取并创建独立的云端同步账户'
                : view === 'create-local'
                  ? hasAccounts
                    ? '在本机新增一个互不干扰的独立加密保险库账户'
                    : '首次使用：请选择新建本地独立账户，或从云端恢复已有账户'
                  : `请输入账户「${activeAccount?.name ?? ''}」的主密码以解密进入`}
          </p>
        </div>

        {/* ====================================================================
         * VIEW 1: 多账户管理与切换列表 (accounts)
         * ================================================================== */}
        {view === 'accounts' && (
          <div className="space-y-3.5">
            <div className="max-h-72 space-y-2 overflow-y-auto pr-0.5">
              {accounts.map((acc) => {
                const isRenaming = renamingId === acc.id;
                const isConfirmingDelete = confirmDeleteId === acc.id;

                return (
                  <div
                    key={acc.id}
                    className="rounded-xl border border-theme-border bg-theme-elevated/65 p-3 transition-colors hover:border-theme-accent/45"
                  >
                    {isRenaming ? (
                      <div className="flex items-center gap-1.5">
                        <Input
                          value={renameDraft}
                          onChange={(e) => setRenameDraft(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === 'Enter') {
                              void handleSaveRename(acc.id);
                            } else if (e.key === 'Escape') {
                              setRenamingId(null);
                            }
                          }}
                          placeholder="输入新的账户名称"
                          className="h-7 text-xs"
                          autoFocus
                        />
                        <Button
                          size="sm"
                          onClick={() => void handleSaveRename(acc.id)}
                        >
                          <Check className="h-3.5 w-3.5" />
                          保存
                        </Button>
                        <Button
                          size="sm"
                          variant="secondary"
                          onClick={() => setRenamingId(null)}
                        >
                          取消
                        </Button>
                      </div>
                    ) : (
                      <div className="flex items-center justify-between gap-2">
                        <button
                          type="button"
                          onClick={() => void handleChooseAccountToUnlock(acc)}
                          className="flex min-w-0 flex-1 items-start gap-2.5 text-left"
                        >
                          <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-theme-accent/30 bg-theme-accent-soft text-theme-accent">
                            {acc.syncEnabled ? (
                              <Cloud className="h-4 w-4" />
                            ) : (
                              <HardDrive className="h-4 w-4" />
                            )}
                          </div>
                          <div className="min-w-0 flex-1">
                            <div className="flex flex-wrap items-center gap-1.5">
                              <span className="truncate text-sm font-semibold text-theme-primary">
                                {acc.name}
                              </span>
                              {renderAccountSyncBadge(acc)}
                            </div>
                            <div className="mt-0.5 truncate text-[11px] text-theme-muted">
                              {acc.syncTarget
                                ? acc.syncTarget
                                : '仅存储于本机加密保险库'}
                              {acc.lastUsedAt
                                ? ` · 上次使用 ${formatLastUsed(acc.lastUsedAt)}`
                                : ''}
                            </div>
                          </div>
                        </button>

                        <div className="flex shrink-0 items-center gap-1">
                          <Button
                            size="sm"
                            onClick={() => void handleChooseAccountToUnlock(acc)}
                          >
                            解锁
                          </Button>
                          <button
                            type="button"
                            title="重命名此账户"
                            onClick={() => {
                              setConfirmDeleteId(null);
                              setRenamingId(acc.id);
                              setRenameDraft(acc.name);
                            }}
                            className="rounded-md p-1.5 text-theme-muted hover:bg-theme-hover hover:text-theme-primary"
                          >
                            <Pencil className="h-3.5 w-3.5" />
                          </button>
                          <button
                            type="button"
                            title="从本机移除此账户"
                            onClick={() => {
                              setRenamingId(null);
                              setConfirmDeleteId((cur) =>
                                cur === acc.id ? null : acc.id
                              );
                            }}
                            className="rounded-md p-1.5 text-theme-muted hover:bg-theme-error-soft hover:text-theme-error"
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      </div>
                    )}

                    {isConfirmingDelete && (
                      <div className="mt-2.5 space-y-2 rounded-lg border border-theme-error/40 bg-theme-error-soft p-2.5 text-[11px] text-theme-error">
                        <p className="leading-relaxed">
                          确定从本机移除账户「<strong>{acc.name}</strong>」吗？
                          {acc.syncEnabled
                            ? '此操作仅删除本机缓存副本，不会删除您云端（WebDAV / VPS）上的备份数据，后续仍可重新恢复。'
                            : '该账户尚未开启云同步，从本机移除后其保存的主机配置将无法找回！'}
                        </p>
                        <div className="flex justify-end gap-1.5">
                          <Button
                            size="sm"
                            variant="secondary"
                            disabled={submitting}
                            onClick={() => setConfirmDeleteId(null)}
                          >
                            取消
                          </Button>
                          <Button
                            size="sm"
                            variant="destructive"
                            disabled={submitting}
                            onClick={() =>
                              void handleConfirmDeleteAccount(acc.id)
                            }
                          >
                            {submitting ? (
                              <Loader2 className="h-3 w-3 animate-spin" />
                            ) : (
                              <Trash2 className="h-3 w-3" />
                            )}
                            确认从本机移除
                          </Button>
                        </div>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>

            {error && (
              <div className="rounded-md border border-theme-error/40 bg-theme-error-soft px-3 py-2 text-xs text-theme-error">
                {error}
              </div>
            )}

            {/* Add New Local OR Cloud Account Buttons */}
            <div className="grid grid-cols-2 gap-2 border-t border-theme-border pt-3">
              <Button
                type="button"
                variant="secondary"
                onClick={() => switchView('create-local')}
              >
                <Plus className="h-3.5 w-3.5 text-theme-accent" />
                新建本地账户
              </Button>
              <Button
                type="button"
                variant="secondary"
                onClick={() => switchView('restore-cloud')}
              >
                <CloudDownload className="h-3.5 w-3.5 text-theme-online" />
                从云端恢复新账户
              </Button>
            </div>

            <div className="rounded-lg border border-theme-border bg-theme-input p-2.5 text-[11px] leading-relaxed text-theme-muted">
              <strong>多账户并存说明：</strong>
              每个账户拥有独立的主密码、主机列表与云同步配置。若之前误建了本地空账户，可直接点击上方右侧垃圾桶图标移除，或直接点击「从云端恢复新账户」拉取远程账户并存使用。
            </div>
          </div>
        )}

        {/* ====================================================================
         * VIEW 2 / 3 / 4: 解锁指定账户 | 新建本地账户 | 从云端恢复账户
         * ================================================================== */}
        {view !== 'accounts' && (
          <>
            {/* Mode Switcher Tabs when creating/restoring */}
            {(view === 'create-local' || view === 'restore-cloud') && (
              <>
                <div className="mb-3.5 grid grid-cols-2 gap-1 rounded-lg border border-theme-border bg-theme-input p-1 text-xs">
                  <button
                    type="button"
                    onClick={() => switchView('create-local')}
                    className={`rounded py-1.5 font-medium transition-colors ${
                      view === 'create-local'
                        ? 'bg-theme-accent-soft text-theme-accent'
                        : 'text-theme-muted hover:text-theme-primary'
                    }`}
                  >
                    新建本地账户
                  </button>
                  <button
                    type="button"
                    onClick={() => switchView('restore-cloud')}
                    className={`rounded py-1.5 font-medium transition-colors ${
                      view === 'restore-cloud'
                        ? 'bg-theme-accent-soft text-theme-accent'
                        : 'text-theme-muted hover:text-theme-primary'
                    }`}
                  >
                    从云端恢复已有账户
                  </button>
                </div>

                {/* Clear Anti-Confusion Guidance Banner */}
                <div className="mb-4 rounded-lg border border-theme-accent/30 bg-theme-accent-soft/35 p-2.5 text-[11px] leading-relaxed text-theme-muted">
                  <div className="flex items-center gap-1.5 font-medium text-theme-accent">
                    <HelpCircle className="h-3.5 w-3.5 shrink-0" />
                    <span>
                      {view === 'create-local'
                        ? '如何选择？首次使用选「新建本地」，已有备份选「从云端恢复」'
                        : '从云端恢复将创建独立本地账户，不会覆盖您本机的其他账户'}
                    </span>
                  </div>
                  <p className="mt-1">
                    {view === 'create-local'
                      ? '即使选错也无需担心：进入软件后随时可点击左下角「退出 / 切换账户」回到此页重新恢复云端账户，多个账户通过「账户名称」区分并可随时切换。'
                      : '恢复完成后，该云端账户将保存在本机账户列表中并自动保持同步，您可在本机多个账户（如本地账户 A 与云端账户 B）之间随时自由切换。'}
                  </p>
                </div>
              </>
            )}

            {/* Current Account Summary Pill in Unlock Mode */}
            {view === 'unlock' && activeAccount && (
              <div className="mb-4 flex items-center justify-between gap-2 rounded-xl border border-theme-border bg-theme-elevated/75 px-3 py-2.5">
                <div className="flex min-w-0 items-center gap-2.5">
                  <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-theme-accent/35 bg-theme-accent-soft text-theme-accent">
                    <User className="h-4 w-4" />
                  </div>
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="truncate text-xs font-semibold text-theme-primary">
                        {activeAccount.name}
                      </span>
                      {renderAccountSyncBadge(activeAccount)}
                    </div>
                    <div className="truncate text-[10px] text-theme-muted">
                      {activeAccount.syncTarget || '本地加密保险库'}
                    </div>
                  </div>
                </div>

                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  onClick={() => switchView('accounts')}
                  title="退出当前解锁页，切换其他账户、新建账户或从云端恢复"
                >
                  <LogOut className="h-3.5 w-3.5" />
                  切换 / 退出
                </Button>
              </div>
            )}

            <form
              onSubmit={(e) => void handleSubmitForm(e)}
              className="space-y-3.5"
            >
              {/* Account Name Field (Create Local OR Restore Cloud) */}
              {(view === 'create-local' || view === 'restore-cloud') && (
                <div className="space-y-1">
                  <label className="text-xs font-medium text-theme-primary">
                    {view === 'create-local'
                      ? '本机账户名称（用于多账户区分与切换）'
                      : '本机账户名称（留空则自动使用云端账号名）'}
                  </label>
                  <div className="relative">
                    <User className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-theme-muted" />
                    <Input
                      value={accountName}
                      onChange={(e) => setAccountName(e.target.value)}
                      placeholder={
                        view === 'create-local'
                          ? '例如：个人服务器 / 工作环境 / 账户 A'
                          : vpsUsername.trim()
                            ? `留空默认命名为「${vpsUsername.trim()}」`
                            : '例如：云端同步库 / 账户 B（可选）'
                      }
                      className="pl-8 text-xs"
                      autoFocus={view === 'create-local'}
                      disabled={submitting}
                    />
                  </div>
                  {duplicateNameConflict && (
                    <p className="text-[11px] text-theme-warn">
                      提示：本机已有账户「{duplicateNameConflict}」，请换一个名称以区分不同账户
                    </p>
                  )}
                </div>
              )}

              {/* Cloud Restore Connection Fields */}
              {view === 'restore-cloud' && (
                <div className="space-y-3 rounded-xl border border-theme-border bg-theme-elevated/45 p-3">
                  <div className="space-y-1.5">
                    <span className="text-xs font-medium text-theme-primary">
                      云端存储类型
                    </span>
                    <div className="grid grid-cols-5 gap-1 rounded-md border border-theme-border bg-theme-input p-0.5 text-[11px]">
                      {(
                        [
                          { id: 'gitee-gist', label: 'Gitee' },
                          { id: 'github-gist', label: 'GitHub' },
                          { id: 'local-dir', label: '云盘目录' },
                          { id: 'webdav', label: 'WebDAV' },
                          { id: 'self-hosted', label: '自建 VPS' },
                        ] as const
                      ).map((item) => (
                        <button
                          key={item.id}
                          type="button"
                          onClick={() => {
                            setRestoreProvider(item.id);
                            setError(null);
                            setWebdavTestHint(null);
                          }}
                          className={`truncate rounded px-1.5 py-1 font-medium transition-colors ${
                            restoreProvider === item.id
                              ? 'bg-theme-accent-soft text-theme-accent'
                              : 'text-theme-muted hover:text-theme-primary'
                          }`}
                        >
                          {item.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  {restoreProvider === 'gitee-gist' ||
                  restoreProvider === 'github-gist' ? (
                    <div className="space-y-2.5">
                      <div className="space-y-1">
                        <label className="text-xs text-theme-primary">
                          {restoreProvider === 'gitee-gist'
                            ? 'Gitee 私人令牌 (PAT)'
                            : 'GitHub Personal Access Token (PAT)'}
                        </label>
                        <Input
                          type="password"
                          value={vpsToken}
                          onChange={(e) => setVpsToken(e.target.value)}
                          placeholder={
                            restoreProvider === 'gitee-gist'
                              ? '粘贴 Gitee 令牌（gists 权限）'
                              : 'ghp_...（gist 权限）'
                          }
                          className="font-mono text-xs"
                          required
                          disabled={submitting}
                        />
                      </div>
                      <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                        <div
                          className={`space-y-1 ${
                            restoreProvider === 'gitee-gist'
                              ? 'sm:col-span-2'
                              : ''
                          }`}
                        >
                          <label className="text-xs text-theme-primary">
                            Gist ID / 链接（可选，留空自动检索）
                          </label>
                          <Input
                            value={restoreGistId}
                            onChange={(e) => setRestoreGistId(e.target.value)}
                            placeholder="留空自动查找包含备份的 Gist"
                            className="font-mono text-xs"
                            disabled={submitting}
                          />
                        </div>
                        {restoreProvider === 'github-gist' && (
                          <div className="space-y-1">
                            <label className="text-xs text-theme-primary">
                              可选本地代理
                            </label>
                            <Input
                              value={restoreProxyUrl}
                              onChange={(e) =>
                                setRestoreProxyUrl(e.target.value)
                              }
                              placeholder="http://127.0.0.1:7890"
                              className="font-mono text-xs"
                              disabled={submitting}
                            />
                          </div>
                        )}
                      </div>
                      <div className="flex items-center gap-2">
                        <Button
                          type="button"
                          size="sm"
                          variant="secondary"
                          disabled={testingWebdav || submitting}
                          onClick={() => void handleTestRestoreGist()}
                        >
                          {testingWebdav && (
                            <Loader2 className="h-3 w-3 animate-spin" />
                          )}
                          检测云端备份
                        </Button>
                      </div>
                      {webdavTestHint && (
                        <div className="rounded border border-theme-online/35 bg-theme-online-soft px-2.5 py-1.5 text-[11px] text-theme-online">
                          {webdavTestHint}
                        </div>
                      )}
                    </div>
                  ) : restoreProvider === 'local-dir' ? (
                    <div className="space-y-2.5">
                      {detectedCloudDirs.length > 0 && (
                        <div className="flex flex-wrap gap-1">
                          {detectedCloudDirs.map((dir) => (
                            <button
                              key={dir.id}
                              type="button"
                              onClick={() => {
                                setRestoreLocalDir(dir.suggestedPath);
                                void handleTestRestoreLocalDir(
                                  dir.suggestedPath
                                );
                              }}
                              className="inline-flex items-center gap-1 rounded border border-theme-border bg-theme-base px-2 py-0.5 text-[11px] text-theme-primary hover:border-theme-accent"
                            >
                              <FolderOpen className="h-3 w-3 text-theme-accent" />
                              <span>{dir.label}</span>
                              {dir.hasExistingVault && (
                                <span className="text-[9px] text-theme-online">
                                  · 已有备份
                                </span>
                              )}
                            </button>
                          ))}
                        </div>
                      )}
                      <div className="space-y-1">
                        <label className="text-xs text-theme-primary">
                          包含 xiziterm-vault.enc.json 的同步目录
                        </label>
                        <div className="flex gap-1.5">
                          <Input
                            value={restoreLocalDir}
                            onChange={(e) => setRestoreLocalDir(e.target.value)}
                            placeholder="D:\夸克网盘\XiZiTerm"
                            className="font-mono text-xs"
                            required
                            disabled={submitting}
                          />
                          <Button
                            type="button"
                            size="sm"
                            variant="secondary"
                            disabled={submitting}
                            onClick={() => {
                              void window.xiziterm.sync
                                .pickLocalSyncDir()
                                .then((res) => {
                                  if (res.ok && res.data) {
                                    setRestoreLocalDir(res.data);
                                    void handleTestRestoreLocalDir(res.data);
                                  }
                                });
                            }}
                          >
                            <FolderOpen className="h-3.5 w-3.5" />
                            浏览
                          </Button>
                        </div>
                      </div>
                      <Button
                        type="button"
                        size="sm"
                        variant="secondary"
                        disabled={testingWebdav || submitting}
                        onClick={() => void handleTestRestoreLocalDir()}
                      >
                        {testingWebdav && (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        )}
                        检测本地同步备份
                      </Button>
                      {webdavTestHint && (
                        <div className="rounded border border-theme-online/35 bg-theme-online-soft px-2.5 py-1.5 text-[11px] text-theme-online">
                          {webdavTestHint}
                        </div>
                      )}
                    </div>
                  ) : restoreProvider === 'webdav' ? (
                    <>
                      <div className="flex flex-wrap items-center gap-1">
                        <span className="mr-1 text-[11px] text-theme-muted">
                          常用网盘预设:
                        </span>
                        {WEBDAV_PRESETS.map((preset) => (
                          <button
                            key={preset.id}
                            type="button"
                            onClick={() => {
                              setWebdavPreset(preset.id);
                              setWebdavUrl(preset.url);
                              setWebdavTestHint(null);
                            }}
                            className={`rounded border px-2 py-0.5 text-[11px] transition-colors ${
                              webdavPreset === preset.id
                                ? 'border-theme-accent bg-theme-accent-soft text-theme-accent'
                                : 'border-theme-border bg-theme-base text-theme-muted hover:text-theme-primary'
                            }`}
                          >
                            {preset.label}
                          </button>
                        ))}
                      </div>

                      {activePresetHint && (
                        <div className="text-[11px] leading-relaxed text-theme-muted">
                          {activePresetHint}
                        </div>
                      )}

                      <div className="grid grid-cols-12 gap-2">
                        <div className="col-span-8 space-y-1">
                          <label className="text-xs font-medium text-theme-primary">
                            WebDAV 地址
                          </label>
                          <Input
                            value={webdavUrl}
                            onChange={(e) => setWebdavUrl(e.target.value)}
                            placeholder="https://dav.jianguoyun.com/dav/"
                            className="font-mono text-xs"
                            required
                            disabled={submitting}
                          />
                        </div>
                        <div className="col-span-4 space-y-1">
                          <label className="text-xs font-medium text-theme-primary">
                            同步目录
                          </label>
                          <Input
                            value={webdavDir}
                            onChange={(e) => setWebdavDir(e.target.value)}
                            placeholder="/XiZiTerm"
                            className="font-mono text-xs"
                            required
                            disabled={submitting}
                          />
                        </div>
                      </div>

                      <div className="grid grid-cols-2 gap-2.5">
                        <div className="space-y-1">
                          <label className="text-xs text-theme-primary">
                            WebDAV 账号
                          </label>
                          <Input
                            value={vpsUsername}
                            onChange={(e) => setVpsUsername(e.target.value)}
                            placeholder="邮箱或用户名"
                            required
                            disabled={submitting}
                          />
                        </div>
                        <div className="space-y-1">
                          <label className="text-xs text-theme-primary">
                            WebDAV 应用密码
                          </label>
                          <Input
                            type="password"
                            value={vpsPassword}
                            onChange={(e) => setVpsPassword(e.target.value)}
                            placeholder="应用专用密码"
                            required
                            disabled={submitting}
                          />
                        </div>
                      </div>

                      <div className="flex items-center justify-between gap-2">
                        <Button
                          type="button"
                          size="sm"
                          variant="secondary"
                          disabled={testingWebdav || submitting}
                          onClick={() => void handleTestRestoreWebdav()}
                        >
                          {testingWebdav && (
                            <Loader2 className="h-3 w-3 animate-spin" />
                          )}
                          测试连通性与云端备份文件
                        </Button>
                      </div>

                      {detectedShares.length > 0 && (
                        <div className="space-y-1 rounded border border-theme-border bg-theme-base p-2 text-[11px]">
                          <div className="text-theme-muted">
                            检测到共享文件夹（点击一键填入目录）：
                          </div>
                          <div className="flex flex-wrap gap-1">
                            {detectedShares.map((sh) => {
                              const suggested = `/${sh}/XiZiTerm`;
                              return (
                                <button
                                  key={sh}
                                  type="button"
                                  onClick={() => {
                                    setWebdavDir(suggested);
                                    void handleTestRestoreWebdav(suggested);
                                  }}
                                  className="rounded border border-theme-accent/40 bg-theme-accent-soft px-2 py-0.5 font-mono text-[10px] text-theme-accent"
                                >
                                  {suggested}
                                </button>
                              );
                            })}
                          </div>
                        </div>
                      )}

                      {webdavTestHint && (
                        <div className="rounded border border-theme-online/35 bg-theme-online-soft px-2.5 py-1.5 text-[11px] text-theme-online">
                          {webdavTestHint}
                        </div>
                      )}
                    </>
                  ) : (
                    <>
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-theme-primary">
                          VPS 同步服务器地址 (URL)
                        </label>
                        <Input
                          value={serverUrl}
                          onChange={(e) => setServerUrl(e.target.value)}
                          placeholder="https://sync.yourdomain.com 或 http://ip:8787"
                          className="font-mono text-xs"
                          required
                          disabled={submitting}
                        />
                      </div>

                      <div className="flex items-center justify-between text-xs">
                        <span className="text-theme-muted">VPS 认证方式</span>
                        <div className="inline-flex rounded border border-theme-border bg-theme-input p-0.5 text-[11px]">
                          <button
                            type="button"
                            onClick={() => setRestoreAuthMode('password')}
                            className={`rounded px-2 py-0.5 ${
                              restoreAuthMode === 'password'
                                ? 'bg-theme-accent-soft text-theme-accent'
                                : 'text-theme-muted'
                            }`}
                          >
                            账号密码
                          </button>
                          <button
                            type="button"
                            onClick={() => setRestoreAuthMode('token')}
                            className={`rounded px-2 py-0.5 ${
                              restoreAuthMode === 'token'
                                ? 'bg-theme-accent-soft text-theme-accent'
                                : 'text-theme-muted'
                            }`}
                          >
                            Token
                          </button>
                        </div>
                      </div>

                      {restoreAuthMode === 'password' ? (
                        <div className="grid grid-cols-2 gap-2.5">
                          <div className="space-y-1">
                            <label className="text-xs text-theme-primary">
                              VPS 用户名
                            </label>
                            <Input
                              value={vpsUsername}
                              onChange={(e) => setVpsUsername(e.target.value)}
                              placeholder="username"
                              required
                              disabled={submitting}
                            />
                          </div>
                          <div className="space-y-1">
                            <label className="text-xs text-theme-primary">
                              VPS 登录密码
                            </label>
                            <Input
                              type="password"
                              value={vpsPassword}
                              onChange={(e) => setVpsPassword(e.target.value)}
                              placeholder="VPS 密码"
                              required
                              disabled={submitting}
                            />
                          </div>
                        </div>
                      ) : (
                        <div className="space-y-1">
                          <label className="text-xs text-theme-primary">
                            认证 Bearer Token
                          </label>
                          <Input
                            type="password"
                            value={vpsToken}
                            onChange={(e) => setVpsToken(e.target.value)}
                            placeholder="nt_..."
                            className="font-mono text-xs"
                            required
                            disabled={submitting}
                          />
                        </div>
                      )}
                    </>
                  )}
                </div>
              )}

              {/* Master Password Input */}
              <div className="space-y-1.5">
                <label className="text-xs font-medium text-theme-primary">
                  {view === 'restore-cloud'
                    ? '云端保险库主密码 (Master Password)'
                    : '主密码 (Master Password)'}
                </label>
                <div className="relative">
                  <KeyRound className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-theme-muted" />
                  <Input
                    type={showPassword ? 'text' : 'password'}
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    placeholder={
                      view === 'create-local'
                        ? '至少 6 位，建议混合大小写与数字'
                        : view === 'restore-cloud'
                          ? '输入创建该云端保险库时设置的主密码'
                          : `输入账户「${activeAccount?.name ?? ''}」的主密码`
                    }
                    className="pl-9 pr-9 font-mono"
                    autoFocus={view === 'unlock'}
                    disabled={submitting}
                  />
                  <button
                    type="button"
                    onClick={() => setShowPassword((v) => !v)}
                    className="absolute right-2.5 top-1/2 -translate-y-1/2 text-theme-muted hover:text-theme-primary"
                    tabIndex={-1}
                  >
                    {showPassword ? (
                      <EyeOff className="h-4 w-4" />
                    ) : (
                      <Eye className="h-4 w-4" />
                    )}
                  </button>
                </div>
                {view === 'create-local' && password.length > 0 && (
                  <div className="space-y-1 pt-1">
                    <div className="h-1.5 w-full overflow-hidden rounded-full bg-theme-border">
                      <div
                        className={`h-full transition-all duration-200 ${strength.color} ${strength.width}`}
                      />
                    </div>
                    <div className="flex justify-between text-[11px] text-theme-muted">
                      <span>密钥派生: PBKDF2-SHA512 (600,000 次)</span>
                      <span>强度: {strength.label}</span>
                    </div>
                  </div>
                )}
              </div>

              {view === 'create-local' && (
                <div className="space-y-1.5">
                  <label className="text-xs font-medium text-theme-primary">
                    确认主密码
                  </label>
                  <Input
                    type={showPassword ? 'text' : 'password'}
                    value={confirmPassword}
                    onChange={(e) => setConfirmPassword(e.target.value)}
                    placeholder="再次输入主密码"
                    className="font-mono"
                    disabled={submitting}
                  />
                </div>
              )}

              {error && (
                <div className="rounded-md border border-theme-error/40 bg-theme-error-soft px-3 py-2 text-xs text-theme-error">
                  {error}
                </div>
              )}

              <Button
                type="submit"
                className="w-full"
                disabled={submitting || !password}
              >
                {submitting ? (
                  <>
                    <Loader2 className="h-4 w-4 animate-spin" />
                    {view === 'restore-cloud'
                      ? '正在拉取密文并本地解密...'
                      : '正在执行密钥派生...'}
                  </>
                ) : view === 'restore-cloud' ? (
                  '连接云端并恢复为独立账户'
                ) : view === 'create-local' ? (
                  '创建加密账户并进入'
                ) : (
                  `解锁账户「${activeAccount?.name ?? ''}」`
                )}
              </Button>
            </form>

            {/* Quick Multi-Account Footer Actions in Unlock Mode */}
            {view === 'unlock' && (
              <div className="mt-4 space-y-2 border-t border-theme-border pt-3.5">
                <div className="flex flex-wrap items-center justify-between gap-1.5 text-xs">
                  <button
                    type="button"
                    onClick={() => switchView('accounts')}
                    className="inline-flex items-center gap-1 text-theme-accent hover:underline"
                  >
                    <Users className="h-3.5 w-3.5" />
                    {accounts.length > 1
                      ? `切换其他本地账户 (${accounts.length})`
                      : '管理或移除当前本地账户'}
                  </button>
                  <div className="flex items-center gap-3">
                    <button
                      type="button"
                      onClick={() => switchView('create-local')}
                      className="inline-flex items-center gap-1 text-theme-muted hover:text-theme-primary"
                    >
                      <Plus className="h-3 w-3" />
                      新建账户
                    </button>
                    <button
                      type="button"
                      onClick={() => switchView('restore-cloud')}
                      className="inline-flex items-center gap-1 text-theme-online hover:underline"
                    >
                      <CloudDownload className="h-3.5 w-3.5" />
                      从云端恢复新账户
                    </button>
                  </div>
                </div>
              </div>
            )}

            <div className="mt-4 rounded-lg border border-theme-border bg-theme-input p-3 text-[11px] leading-relaxed text-theme-muted">
              <div className="flex items-center gap-1.5 font-medium text-theme-accent">
                <ShieldCheck className="h-3.5 w-3.5" />
                <span>端到端零知识加密 · 多账户独立隔离 (AES-256-GCM)</span>
              </div>
              <p className="mt-1">
                本机每个账户的数据、主密码与云同步凭据完全独立隔离，主密码永不落盘也不上传至任何服务器。
              </p>
            </div>
          </>
        )}
      </div>

      <StandaloneAboutUpdateDialog
        open={aboutModalOpen}
        initialTab={aboutModalTab}
        onClose={() => setAboutModalOpen(false)}
      />
    </div>
  );
}
