import * as React from 'react';
import {
  ArrowLeft,
  BookOpen,
  Check,
  CheckCircle2,
  Cloud,
  CloudOff,
  Copy,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  FolderSync,
  GitBranch,
  HardDrive,
  KeyRound,
  Loader2,
  LogIn,
  LogOut,
  Pause,
  Play,
  Plus,
  RefreshCw,
  ShieldCheck,
  Trash2,
  Unlink,
  UserPlus,
} from 'lucide-react';
import type {
  DetectedCloudFolder,
  SyncProviderType,
} from '@xiziterm/shared';
import { ModalDialog } from '@/components/ui/dialog';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { useVaultStore } from '@/stores/vault.store';
import { useTerminalStore } from '@/stores/terminal.store';

interface SyncSettingsDialogProps {
  open: boolean;
  prefillServerUrl?: string;
  prefillProvider?: SyncProviderType;
  onClose: () => void;
  onOpenGuide: () => void;
}

type BindTab = 'register' | 'login' | 'token';

const NEED_REMOTE_PW_PREFIX = 'NEED_REMOTE_MASTER_PASSWORD:';

const WEBDAV_PRESETS = [
  {
    id: 'jianguoyun',
    label: '坚果云',
    url: 'https://dav.jianguoyun.com/dav/',
    hint: '坚果云提示：请登录坚果云网页版 → 右上角「账户信息」→「安全选项」→「第三方应用管理」添加应用并生成专用应用密码（勿填坚果云登录密码）。',
  },
  {
    id: 'alist',
    label: 'Alist / OpenList',
    url: 'http://127.0.0.1:5244/dav/',
    hint: 'Alist 提示：URL 末尾需带 /dav/（或指定挂载目录如 /dav/aliyun/），并确保该用户勾选了 WebDAV 读取与写入权限。',
  },
  {
    id: 'nextcloud',
    label: 'Nextcloud',
    url: 'https://cloud.example.com/remote.php/dav/files/username/',
    hint: 'Nextcloud 提示：将域名与 username 替换为你的实际账号，建议在「个人设置 → 安全」中创建应用密码。',
  },
  {
    id: 'nas',
    label: '群晖 / 飞牛 NAS',
    url: 'http://192.168.1.100:5005/',
    hint: '飞牛 fnOS / 群晖提示：NAS 的 WebDAV 根目录仅列出共享文件夹，不允许直接在根目录新建 /XiZiTerm。请将「远程同步目录」设为「/共享文件夹名/XiZiTerm」（填好账号密码后点「测试 WebDAV 连通性」可自动列出你的共享文件夹一键点选）。',
  },
] as const;

function formatSyncTime(ms: number | null): string {
  if (!ms) return '尚未同步';
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(
    d.getHours()
  )}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function SyncSettingsDialog({
  open,
  prefillServerUrl,
  prefillProvider,
  onClose,
  onOpenGuide,
}: SyncSettingsDialogProps) {
  const vaultStatus = useVaultStore((s) => s.status);
  const syncStatus = useVaultStore((s) => s.syncStatus);
  const loadSyncStatus = useVaultStore((s) => s.loadSyncStatus);
  const refreshData = useVaultStore((s) => s.refreshData);
  const logoutVault = useVaultStore((s) => s.logoutVault);
  const resetAllTabs = useTerminalStore((s) => s.resetAll);

  const [providerTab, setProviderTab] =
    React.useState<SyncProviderType>('webdav');

  // Self-hosted form state
  const [tab, setTab] = React.useState<BindTab>('register');
  const [serverUrl, setServerUrl] = React.useState('http://127.0.0.1:8787');
  const [username, setUsername] = React.useState('');
  const [password, setPassword] = React.useState('');
  const [inviteCode, setInviteCode] = React.useState('');
  const [tokenInput, setTokenInput] = React.useState('');

  // WebDAV form state
  const [webdavPreset, setWebdavPreset] = React.useState<string>('jianguoyun');
  const [webdavUrl, setWebdavUrl] = React.useState(
    'https://dav.jianguoyun.com/dav/'
  );
  const [webdavDir, setWebdavDir] = React.useState('/XiZiTerm');
  const [webdavUser, setWebdavUser] = React.useState('');
  const [webdavPass, setWebdavPass] = React.useState('');
  const [showWebdavPass, setShowWebdavPass] = React.useState(false);

  // Gist (Gitee / GitHub) form state
  const [gistToken, setGistToken] = React.useState('');
  const [showGistToken, setShowGistToken] = React.useState(false);
  const [gistIdInput, setGistIdInput] = React.useState('');
  const [gistProxyUrl, setGistProxyUrl] = React.useState('');

  // Local Cloud Folder form state
  const [localDirPath, setLocalDirPath] = React.useState('');
  const [detectedCloudDirs, setDetectedCloudDirs] = React.useState<
    DetectedCloudFolder[]
  >([]);
  const [localDirHasVault, setLocalDirHasVault] = React.useState<
    boolean | null
  >(null);

  // Remote KDF adoption state (when remote already has a vault with different salt)
  const [needRemoteMasterPw, setNeedRemoteMasterPw] = React.useState(false);
  const [remoteMasterPw, setRemoteMasterPw] = React.useState('');

  const [testing, setTesting] = React.useState(false);
  const [addingTarget, setAddingTarget] = React.useState(false);
  const [testOkMsg, setTestOkMsg] = React.useState<string | null>(null);
  const [detectedShares, setDetectedShares] = React.useState<string[]>([]);
  const [shareWarnMsg, setShareWarnMsg] = React.useState<string | null>(null);
  const [busy, setBusy] = React.useState(false);
  const [syncMsg, setSyncMsg] = React.useState<string | null>(null);
  const [error, setError] = React.useState<string | null>(null);
  const [copiedToken, setCopiedToken] = React.useState(false);

  React.useEffect(() => {
    if (!open) return;
    setAddingTarget(false);
    setError(null);
    setTestOkMsg(null);
    setDetectedShares([]);
    setShareWarnMsg(null);
    setSyncMsg(null);
    setNeedRemoteMasterPw(false);
    setRemoteMasterPw('');
    setLocalDirHasVault(null);
    void loadSyncStatus();
    void window.xiziterm.sync.detectLocalCloudDirs().then((res) => {
      if (res.ok && res.data) {
        setDetectedCloudDirs(res.data);
      }
    });

    if (prefillProvider) {
      setProviderTab(prefillProvider);
    } else if (syncStatus?.provider) {
      setProviderTab(syncStatus.provider);
    }

    if (prefillServerUrl) {
      setServerUrl(prefillServerUrl);
      setProviderTab('self-hosted');
    } else if (syncStatus?.serverUrl) {
      if (syncStatus.provider === 'webdav') {
        setWebdavUrl(syncStatus.serverUrl);
        if (syncStatus.webdavRemoteDir) {
          setWebdavDir(syncStatus.webdavRemoteDir);
        }
        if (syncStatus.username) {
          setWebdavUser(syncStatus.username);
        }
      } else if (
        syncStatus.provider === 'gitee-gist' ||
        syncStatus.provider === 'github-gist'
      ) {
        setGistIdInput(syncStatus.gistId ?? '');
        setGistProxyUrl(syncStatus.proxyUrl ?? '');
      } else if (syncStatus.provider === 'local-dir') {
        setLocalDirPath(syncStatus.serverUrl);
      } else {
        setServerUrl(syncStatus.serverUrl);
        if (syncStatus.username) {
          setUsername(syncStatus.username);
        }
      }
    }
  }, [
    open,
    prefillServerUrl,
    prefillProvider,
    loadSyncStatus,
    syncStatus?.provider,
    syncStatus?.serverUrl,
    syncStatus?.username,
    syncStatus?.webdavRemoteDir,
    syncStatus?.gistId,
    syncStatus?.proxyUrl,
  ]);

  const handleBindError = (rawError?: string) => {
    const msg = rawError ?? '绑定云同步失败';
    if (msg.startsWith(NEED_REMOTE_PW_PREFIX)) {
      setNeedRemoteMasterPw(true);
      setError(msg.slice(NEED_REMOTE_PW_PREFIX.length));
    } else {
      setError(msg);
    }
  };

  const handleTestSelfHosted = async () => {
    setTesting(true);
    setError(null);
    setTestOkMsg(null);
    try {
      const res = await window.xiziterm.sync.testServer(serverUrl);
      if (!res.ok || !res.data) {
        setError(res.error ?? '无法连接到云同步服务端');
        return;
      }
      setTestOkMsg(`连接成功 · 自建服务端版本 v${res.data.version}`);
    } finally {
      setTesting(false);
    }
  };

  const runWebdavTest = async (targetDirOverride?: string) => {
    setTesting(true);
    setError(null);
    setTestOkMsg(null);
    setShareWarnMsg(null);
    try {
      const res = await window.xiziterm.sync.testWebdav({
        serverUrl: webdavUrl,
        username: webdavUser,
        password: webdavPass,
        remoteDir: targetDirOverride ?? webdavDir,
      });
      if (!res.ok || !res.data) {
        setError(res.error ?? '无法连接到 WebDAV 服务器');
        return;
      }
      if (!res.data.writable) {
        setShareWarnMsg(res.data.message);
        setDetectedShares(res.data.availableShares ?? []);
        return;
      }
      setDetectedShares([]);
      setTestOkMsg(res.data.message);
    } finally {
      setTesting(false);
    }
  };

  const handleSelfHostedSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    setSyncMsg(null);
    try {
      let res;
      if (tab === 'register') {
        res = await window.xiziterm.sync.register({
          serverUrl,
          username,
          password,
          inviteCode: inviteCode.trim() || undefined,
        });
      } else if (tab === 'login') {
        res = await window.xiziterm.sync.login({
          serverUrl,
          username,
          password,
          masterPassword: needRemoteMasterPw
            ? remoteMasterPw || undefined
            : undefined,
        });
      } else {
        res = await window.xiziterm.sync.bindToken({
          serverUrl,
          token: tokenInput,
          masterPassword: needRemoteMasterPw
            ? remoteMasterPw || undefined
            : undefined,
        });
      }

      if (!res.ok) {
        handleBindError(res.error);
        return;
      }

      setPassword('');
      setTokenInput('');
      setRemoteMasterPw('');
      setNeedRemoteMasterPw(false);
      setAddingTarget(false);
      await loadSyncStatus();
      await refreshData();
      setSyncMsg('自托管云同步节点已添加并完成多端冗余同步！');
    } finally {
      setBusy(false);
    }
  };

  const handleWebdavSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    setSyncMsg(null);
    try {
      const res = await window.xiziterm.sync.bindWebdav({
        serverUrl: webdavUrl,
        username: webdavUser,
        password: webdavPass,
        remoteDir: webdavDir,
        masterPassword: needRemoteMasterPw
          ? remoteMasterPw || undefined
          : undefined,
      });

      if (!res.ok) {
        handleBindError(res.error);
        return;
      }

      setWebdavPass('');
      setRemoteMasterPw('');
      setNeedRemoteMasterPw(false);
      setAddingTarget(false);
      await loadSyncStatus();
      await refreshData();
      setSyncMsg('WebDAV 云盘同步节点已添加并完成多端冗余同步！');
    } finally {
      setBusy(false);
    }
  };

  const handleTestGist = async () => {
    if (providerTab !== 'gitee-gist' && providerTab !== 'github-gist') return;
    setTesting(true);
    setError(null);
    setTestOkMsg(null);
    try {
      const res = await window.xiziterm.sync.testGist({
        provider: providerTab,
        token: gistToken,
        gistId: gistIdInput.trim() || undefined,
        proxyUrl:
          providerTab === 'github-gist'
            ? gistProxyUrl.trim() || undefined
            : undefined,
      });
      if (!res.ok || !res.data) {
        setError(res.error ?? '测试 Gist 连接失败');
        return;
      }
      if (res.data.gistId && !gistIdInput.trim()) {
        setGistIdInput(res.data.gistId);
      }
      setTestOkMsg(res.data.message);
    } finally {
      setTesting(false);
    }
  };

  const handleGistSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (providerTab !== 'gitee-gist' && providerTab !== 'github-gist') return;
    setBusy(true);
    setError(null);
    setSyncMsg(null);
    try {
      const res = await window.xiziterm.sync.bindGist({
        provider: providerTab,
        token: gistToken,
        gistId: gistIdInput.trim() || undefined,
        proxyUrl:
          providerTab === 'github-gist'
            ? gistProxyUrl.trim() || undefined
            : undefined,
        masterPassword: needRemoteMasterPw
          ? remoteMasterPw || undefined
          : undefined,
      });
      if (!res.ok) {
        handleBindError(res.error);
        return;
      }
      setGistToken('');
      setRemoteMasterPw('');
      setNeedRemoteMasterPw(false);
      setAddingTarget(false);
      await loadSyncStatus();
      await refreshData();
      setSyncMsg(
        `${
          providerTab === 'gitee-gist' ? 'Gitee 代码片段' : 'GitHub Gist'
        } 节点已添加并完成多端冗余同步！`
      );
    } finally {
      setBusy(false);
    }
  };

  const handlePickLocalDir = async () => {
    const res = await window.xiziterm.sync.pickLocalSyncDir();
    if (res.ok && res.data) {
      setLocalDirPath(res.data);
      setTestOkMsg(null);
      setLocalDirHasVault(null);
      setError(null);
      void handleTestLocalDir(res.data);
    }
  };

  const handleTestLocalDir = async (dirOverride?: string) => {
    const target = (dirOverride ?? localDirPath).trim();
    if (!target) return;
    setTesting(true);
    setError(null);
    setTestOkMsg(null);
    try {
      const res = await window.xiziterm.sync.testLocalDir(target);
      if (!res.ok || !res.data) {
        setError(res.error ?? '检测本地同步目录失败');
        return;
      }
      setLocalDirHasVault(res.data.hasVaultFile);
      if (!res.data.writable) {
        setError(res.data.message);
        return;
      }
      setTestOkMsg(
        `${res.data.detectedProviderLabel} · ${res.data.message}`
      );
    } finally {
      setTesting(false);
    }
  };

  const handleLocalDirSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    setSyncMsg(null);
    try {
      const res = await window.xiziterm.sync.bindLocalDir({
        localDir: localDirPath,
        masterPassword: needRemoteMasterPw
          ? remoteMasterPw || undefined
          : undefined,
      });
      if (!res.ok) {
        handleBindError(res.error);
        return;
      }
      setRemoteMasterPw('');
      setNeedRemoteMasterPw(false);
      setAddingTarget(false);
      await loadSyncStatus();
      await refreshData();
      setSyncMsg('本地云盘同步目录节点已添加并完成多端冗余同步！');
    } finally {
      setBusy(false);
    }
  };

  const handleManualSync = async (forceFull: boolean, targetId?: string) => {
    setBusy(true);
    setError(null);
    setSyncMsg(null);
    try {
      const res = await window.xiziterm.sync.syncNow({ forceFull, targetId });
      if (!res.ok || !res.data) {
        setError(res.error ?? '同步失败');
        return;
      }
      await loadSyncStatus();
      await refreshData();
      const { pulledCount, pushedCount, conflictCount } = res.data;
      setSyncMsg(
        `${targetId ? '单节点' : '多端'}同步完成：拉取 ${pulledCount} 条 · 推送 ${pushedCount} 条${
          conflictCount > 0 ? ` · 处理冲突 ${conflictCount} 条` : ''
        }`
      );
    } finally {
      setBusy(false);
    }
  };

  const handleToggleTarget = async (targetId: string, enabled: boolean) => {
    setBusy(true);
    setError(null);
    setSyncMsg(null);
    try {
      const res = await window.xiziterm.sync.toggleTarget(targetId, enabled);
      if (!res.ok) {
        setError(res.error ?? '切换节点状态失败');
        return;
      }
      await loadSyncStatus();
    } finally {
      setBusy(false);
    }
  };

  const handleRemoveTarget = async (targetId: string, targetName: string) => {
    if (
      !window.confirm(
        `确定移除同步节点「${targetName}」？本地数据与其他同步节点均不会受影响。`
      )
    ) {
      return;
    }
    setBusy(true);
    setError(null);
    setSyncMsg(null);
    try {
      const res = await window.xiziterm.sync.removeTarget(targetId);
      if (!res.ok) {
        setError(res.error ?? '移除同步节点失败');
        return;
      }
      await loadSyncStatus();
    } finally {
      setBusy(false);
    }
  };

  const handleToggleOption = async (
    key: 'autoSyncOnUnlock' | 'autoPushOnChange',
    value: boolean
  ) => {
    const res = await window.xiziterm.sync.updateOptions({ [key]: value });
    if (res.ok) {
      await loadSyncStatus();
    }
  };

  const handleCopyToken = async (targetId?: string) => {
    const res = await window.xiziterm.sync.getToken(targetId);
    if (res.ok && res.data) {
      await navigator.clipboard.writeText(res.data);
      setCopiedToken(true);
      window.setTimeout(() => setCopiedToken(false), 1800);
    }
  };

  const handleDisconnect = async () => {
    if (
      !window.confirm(
        '确定断开当前账户的全部云同步节点？本地所有主机、分组和快捷命令数据都会完整保留。'
      )
    ) {
      return;
    }
    setBusy(true);
    setError(null);
    setSyncMsg(null);
    try {
      await window.xiziterm.sync.disconnect();
      setAddingTarget(false);
      await loadSyncStatus();
    } finally {
      setBusy(false);
    }
  };

  const targets = syncStatus?.targets ?? [];
  const enabledTargets = targets.filter((t) => t.enabled);
  const showDashboard = targets.length > 0 && !addingTarget;
  const activePresetHint = WEBDAV_PRESETS.find(
    (p) => p.id === webdavPreset
  )?.hint;

  return (
    <ModalDialog
      open={open}
      onClose={onClose}
      title="云端加密同步 (E2EE)"
      description="支持同一账户绑定多个云同步节点实现多端冗余备份与自动合并（Gitee / GitHub / 本地云盘 / WebDAV / 自建 VPS）"
      className="max-w-2xl"
    >
      <div className="space-y-4">
        {showDashboard && syncStatus ? (
          <>
            {/* Multi-Target Redundant Sync Summary Header */}
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-emerald-500/35 bg-emerald-500/5 p-3.5 text-xs">
              <div className="space-y-1">
                <div className="flex items-center gap-2 font-semibold text-emerald-300">
                  <Cloud className="h-4 w-4" />
                  <span>
                    {enabledTargets.length > 1
                      ? `多端冗余同步已就绪（启用 ${enabledTargets.length} / 共 ${targets.length} 个节点）`
                      : `已配置 ${targets.length} 个同步节点（当前启用 ${enabledTargets.length} 个）`}
                  </span>
                </div>
                <p className="text-[11px] text-slate-400">
                  每次同步自动跨节点双向合并收敛；单个节点离线或限流时其余节点仍正常同步。
                  {syncStatus.pendingCount > 0 && (
                    <span className="ml-1.5 text-amber-300">
                      （当前 {syncStatus.pendingCount} 条待推送）
                    </span>
                  )}
                </p>
              </div>
              <Button
                type="button"
                size="sm"
                onClick={() => {
                  setAddingTarget(true);
                  setError(null);
                  setSyncMsg(null);
                  setTestOkMsg(null);
                  setShareWarnMsg(null);
                  setNeedRemoteMasterPw(false);
                }}
              >
                <Plus className="h-3.5 w-3.5" />
                新增冗余同步节点
              </Button>
            </div>

            {syncStatus.lastError && (
              <div className="rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-[11px] text-amber-200">
                {syncStatus.lastError}
              </div>
            )}

            {/* Configured Sync Targets List */}
            <div className="max-h-72 space-y-2.5 overflow-y-auto pr-0.5">
              {targets.map((target) => {
                const isTargetSyncing = target.state === 'syncing';
                const isTargetErr = target.state === 'error';
                const statusBadge = !target.enabled ? (
                  <span className="rounded bg-slate-800 px-1.5 py-0.5 text-[10px] text-slate-400">
                    已暂停
                  </span>
                ) : isTargetSyncing ? (
                  <span className="inline-flex items-center gap-1 rounded bg-cyan-500/20 px-1.5 py-0.5 text-[10px] text-cyan-300">
                    <Loader2 className="h-2.5 w-2.5 animate-spin" />
                    同步中
                  </span>
                ) : isTargetErr ? (
                  <span className="rounded bg-rose-500/20 px-1.5 py-0.5 text-[10px] text-rose-300">
                    异常
                  </span>
                ) : (
                  <span className="rounded bg-emerald-500/20 px-1.5 py-0.5 text-[10px] text-emerald-300">
                    {target.lastSyncedAt ? '已同步' : '待同步'}
                  </span>
                );

                return (
                  <div
                    key={target.id}
                    className={`rounded-lg border p-3 text-xs transition-colors ${
                      !target.enabled
                        ? 'border-slate-800/80 bg-slate-950/35 opacity-75'
                        : isTargetErr
                          ? 'border-rose-500/40 bg-rose-500/5'
                          : 'border-slate-800 bg-slate-950/60'
                    }`}
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-2">
                        {target.provider === 'webdav' ? (
                          <FolderSync className="h-4 w-4 shrink-0 text-emerald-400" />
                        ) : target.provider === 'gitee-gist' ||
                          target.provider === 'github-gist' ? (
                          <GitBranch className="h-4 w-4 shrink-0 text-cyan-400" />
                        ) : target.provider === 'local-dir' ? (
                          <HardDrive className="h-4 w-4 shrink-0 text-emerald-400" />
                        ) : (
                          <Cloud className="h-4 w-4 shrink-0 text-cyan-400" />
                        )}
                        <span className="truncate font-semibold text-slate-100">
                          {target.name}
                        </span>
                        {statusBadge}
                        <span className="rounded bg-slate-900 px-1.5 py-0.5 font-mono text-[10px] text-cyan-300">
                          {target.provider === 'self-hosted' ? 'Seq' : 'Rev'} #
                          {target.lastServerSeq}
                        </span>
                      </div>

                      <div className="flex shrink-0 items-center gap-1">
                        <Button
                          type="button"
                          size="sm"
                          variant="secondary"
                          disabled={!target.enabled || busy}
                          onClick={() => void handleManualSync(false, target.id)}
                          className="h-6 px-2 text-[11px]"
                        >
                          <RefreshCw className="h-3 w-3" />
                          同步
                        </Button>
                        <Button
                          type="button"
                          size="sm"
                          variant="ghost"
                          disabled={busy}
                          onClick={() =>
                            void handleToggleTarget(target.id, !target.enabled)
                          }
                          title={target.enabled ? '暂停此同步节点' : '恢复启用此同步节点'}
                          className="h-6 px-2 text-[11px] text-slate-300 hover:text-cyan-300"
                        >
                          {target.enabled ? (
                            <>
                              <Pause className="h-3 w-3" />
                              暂停
                            </>
                          ) : (
                            <>
                              <Play className="h-3 w-3" />
                              启用
                            </>
                          )}
                        </Button>
                        <Button
                          type="button"
                          size="sm"
                          variant="ghost"
                          disabled={busy}
                          onClick={() =>
                            void handleRemoveTarget(target.id, target.name)
                          }
                          title="仅移除此同步节点"
                          className="h-6 px-1.5 text-rose-400 hover:bg-rose-500/15 hover:text-rose-300"
                        >
                          <Trash2 className="h-3 w-3" />
                        </Button>
                      </div>
                    </div>

                    <div className="mt-2 space-y-0.5 font-mono text-[11px] text-slate-400">
                      <div className="flex items-center justify-between gap-2">
                        <span className="truncate">
                          {target.provider === 'local-dir'
                            ? target.serverUrl
                            : target.provider === 'webdav'
                              ? `${target.serverUrl} (${target.webdavRemoteDir || '/XiZiTerm'})`
                              : target.serverUrl}
                        </span>
                        <div className="flex shrink-0 items-center gap-1 font-sans">
                          {(target.provider === 'gitee-gist' ||
                            target.provider === 'github-gist') &&
                            target.serverUrl.startsWith('http') && (
                              <button
                                type="button"
                                onClick={() =>
                                  void window.xiziterm.app.openExternalUrl(
                                    target.serverUrl
                                  )
                                }
                                className="inline-flex items-center gap-1 rounded border border-slate-700 px-1.5 py-0.5 text-[10px] text-cyan-300 hover:border-cyan-500/60"
                              >
                                <ExternalLink className="h-2.5 w-2.5" />
                                Gist
                              </button>
                            )}
                          {target.provider === 'self-hosted' && (
                            <button
                              type="button"
                              onClick={() => void handleCopyToken(target.id)}
                              className="inline-flex items-center gap-1 rounded border border-slate-700 px-1.5 py-0.5 text-[10px] text-slate-300 hover:border-cyan-500/60 hover:text-cyan-300"
                            >
                              {copiedToken ? (
                                <Check className="h-2.5 w-2.5 text-emerald-400" />
                              ) : (
                                <Copy className="h-2.5 w-2.5" />
                              )}
                              Token
                            </button>
                          )}
                        </div>
                      </div>
                      <div className="flex flex-wrap items-center gap-x-3 text-[10px] text-slate-500">
                        <span>最近同步: {formatSyncTime(target.lastSyncedAt)}</span>
                        {target.gistId && <span>ID: {target.gistId}</span>}
                        {target.proxyUrl && <span>代理: {target.proxyUrl}</span>}
                      </div>
                    </div>

                    {target.lastError && (
                      <div className="mt-2 rounded border border-rose-500/30 bg-rose-500/10 px-2 py-1 text-[10px] text-rose-300">
                        异常: {target.lastError}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>

            {/* Global Sync Action Buttons */}
            <div className="flex flex-wrap gap-2">
              <Button
                onClick={() => void handleManualSync(false)}
                disabled={busy || enabledTargets.length === 0}
                className="flex-1"
              >
                {busy ? (
                  <Loader2 className="h-4 w-4 animate-spin" />
                ) : (
                  <RefreshCw className="h-4 w-4" />
                )}
                立即同步全部启用节点 ({enabledTargets.length})
              </Button>
              <Button
                variant="secondary"
                onClick={() => void handleManualSync(true)}
                disabled={busy || enabledTargets.length === 0}
              >
                强制全量对齐全部
              </Button>
            </div>

            {/* Auto-Sync Toggles */}
            <div className="space-y-2 rounded-lg border border-slate-800 bg-slate-950/50 p-3 text-xs">
              <label className="flex cursor-pointer items-center justify-between">
                <span className="text-slate-300">启动解锁保险库时自动同步</span>
                <input
                  type="checkbox"
                  checked={syncStatus.autoSyncOnUnlock}
                  onChange={(e) =>
                    void handleToggleOption('autoSyncOnUnlock', e.target.checked)
                  }
                  className="h-4 w-4 accent-cyan-500"
                />
              </label>
              <label className="flex cursor-pointer items-center justify-between">
                <span className="text-slate-300">
                  主机 / 分组 / 快捷命令变更后自动推送至全部启用节点
                </span>
                <input
                  type="checkbox"
                  checked={syncStatus.autoPushOnChange}
                  onChange={(e) =>
                    void handleToggleOption('autoPushOnChange', e.target.checked)
                  }
                  className="h-4 w-4 accent-cyan-500"
                />
              </label>
            </div>

            {/* Footer Controls */}
            <div className="flex items-center justify-between border-t border-slate-800 pt-3">
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={onOpenGuide}
                className="text-slate-400 hover:text-cyan-300"
              >
                <BookOpen className="h-3.5 w-3.5" />
                同步说明 / 部署指南
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={busy}
                onClick={() => void handleDisconnect()}
                className="text-rose-400 hover:bg-rose-500/15 hover:text-rose-300"
              >
                <Unlink className="h-3.5 w-3.5" />
                断开全部同步
              </Button>
            </div>
          </>
        ) : (
          <>
            {targets.length > 0 && addingTarget && (
              <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs">
                <span className="text-[11px] text-emerald-200">
                  新增的同步节点将与当前已有的 <strong>{targets.length}</strong> 个节点组成多端冗余备份，自动双向合并对齐。
                </span>
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  onClick={() => {
                    setAddingTarget(false);
                    setError(null);
                    setTestOkMsg(null);
                  }}
                >
                  <ArrowLeft className="h-3.5 w-3.5" />
                  返回同步节点列表 ({targets.length})
                </Button>
              </div>
            )}
            {/* Multi-Account Anti-Confusion Guidance Banner */}
            <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-lg border border-cyan-500/30 bg-cyan-500/10 p-3 text-xs">
              <div className="min-w-0 flex-1 leading-relaxed text-slate-200">
                <div className="font-semibold text-cyan-300">
                  当前账户：{vaultStatus?.activeAccountName ?? '默认账户'}
                </div>
                <p className="mt-0.5 text-[11px] text-slate-300">
                  在此绑定会将<strong>当前账户</strong>与远端同步合并。若您希望<strong>保留当前本地账户不变，并另外拉取云端账户并存切换</strong>（或一开始误选了新建本地账户），请点击右侧按钮退出去恢复独立账户。
                </p>
              </div>
              <Button
                type="button"
                size="sm"
                variant="secondary"
                onClick={() => {
                  onClose();
                  resetAllTabs();
                  void logoutVault('restore-cloud');
                }}
                className="shrink-0"
              >
                <LogOut className="h-3.5 w-3.5 text-cyan-400" />
                退出并恢复独立云端账户
              </Button>
            </div>

            {/* Top 5-Provider Mode Switcher */}
            <div className="grid grid-cols-5 gap-1 rounded-xl border border-slate-800 bg-slate-950/80 p-1 text-[11px]">
              {(
                [
                  { id: 'gitee-gist', label: 'Gitee 片段', sub: '国内直连' },
                  { id: 'github-gist', label: 'GitHub Gist', sub: '开发者' },
                  { id: 'local-dir', label: '本地云盘', sub: '夸克/百度' },
                  { id: 'webdav', label: 'WebDAV', sub: '坚果云/NAS' },
                  { id: 'self-hosted', label: '自建 VPS', sub: 'Docker' },
                ] as const
              ).map((item) => {
                const active = providerTab === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => {
                      setProviderTab(item.id);
                      setError(null);
                      setTestOkMsg(null);
                      setShareWarnMsg(null);
                      setNeedRemoteMasterPw(false);
                    }}
                    className={`flex flex-col items-center justify-center rounded-lg px-1.5 py-1.5 transition-colors ${
                      active
                        ? 'bg-cyan-500/20 text-cyan-200 ring-1 ring-inset ring-cyan-500/40'
                        : 'text-slate-400 hover:text-slate-200'
                    }`}
                  >
                    <span className="truncate font-medium">{item.label}</span>
                    <span className="text-[9px] opacity-75">{item.sub}</span>
                  </button>
                );
              })}
            </div>

            {providerTab === 'gitee-gist' || providerTab === 'github-gist' ? (
              /* === GITEE / GITHUB GIST BIND FORM === */
              <form
                onSubmit={(e) => void handleGistSubmit(e)}
                className="space-y-3.5"
              >
                <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-slate-800/90 bg-slate-950/60 px-3 py-2 text-[11px] text-slate-300">
                  <span>
                    {providerTab === 'gitee-gist'
                      ? '国内免代理高速直连：前往 Gitee 生成私人令牌（仅需勾选 gists 权限）'
                      : '开发者首选：前往 GitHub 生成 Token（仅需勾选 gist 权限）'}
                  </span>
                  <button
                    type="button"
                    onClick={() =>
                      void window.xiziterm.app.openExternalUrl(
                        providerTab === 'gitee-gist'
                          ? 'https://gitee.com/profile/personal_access_tokens/new'
                          : 'https://github.com/settings/tokens/new?scopes=gist&description=XiZiTerm%20E2EE%20Vault%20Sync'
                      )
                    }
                    className="inline-flex shrink-0 items-center gap-1 rounded border border-cyan-500/40 bg-cyan-500/10 px-2 py-0.5 font-medium text-cyan-300 hover:bg-cyan-500/20"
                  >
                    <ExternalLink className="h-3 w-3" />
                    去创建 Token
                  </button>
                </div>

                <div className="space-y-1">
                  <label className="text-xs font-medium text-slate-300">
                    {providerTab === 'gitee-gist'
                      ? 'Gitee 私人令牌 (PAT) *'
                      : 'GitHub Personal Access Token (PAT) *'}
                  </label>
                  <div className="relative">
                    <Input
                      type={showGistToken ? 'text' : 'password'}
                      value={gistToken}
                      onChange={(e) => setGistToken(e.target.value)}
                      placeholder={
                        providerTab === 'gitee-gist'
                          ? '粘贴 Gitee 私人令牌（gists 权限）'
                          : 'ghp_... 或 github_pat_...（gist 权限）'
                      }
                      className="pr-8 font-mono text-xs"
                      required
                    />
                    <button
                      type="button"
                      onClick={() => setShowGistToken((v) => !v)}
                      className="absolute right-2 top-1/2 -translate-y-1/2 text-slate-400 hover:text-slate-200"
                      tabIndex={-1}
                    >
                      {showGistToken ? (
                        <EyeOff className="h-3.5 w-3.5" />
                      ) : (
                        <Eye className="h-3.5 w-3.5" />
                      )}
                    </button>
                  </div>
                </div>

                <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                  <div
                    className={`space-y-1 ${
                      providerTab === 'gitee-gist' ? 'sm:col-span-2' : ''
                    }`}
                  >
                    <label className="text-xs font-medium text-slate-300">
                      Gist ID 或完整链接（可选，留空自动检索 / 新建私密 Gist）
                    </label>
                    <Input
                      value={gistIdInput}
                      onChange={(e) => setGistIdInput(e.target.value)}
                      placeholder={
                        providerTab === 'gitee-gist'
                          ? '留空自动查找或新建，或粘贴 gitee.com/.../codes/xxx'
                          : '留空自动查找或新建，或粘贴 gist.github.com/.../xxx'
                      }
                      className="font-mono text-xs"
                    />
                  </div>
                  {providerTab === 'github-gist' && (
                    <div className="space-y-1">
                      <label className="text-xs font-medium text-slate-300">
                        可选本地代理（HTTP / SOCKS5）
                      </label>
                      <Input
                        value={gistProxyUrl}
                        onChange={(e) => setGistProxyUrl(e.target.value)}
                        placeholder="http://127.0.0.1:7890"
                        className="font-mono text-xs"
                      />
                    </div>
                  )}
                </div>

                <div className="flex flex-wrap items-center justify-between gap-2">
                  <Button
                    type="button"
                    size="sm"
                    variant="secondary"
                    disabled={testing || !gistToken.trim()}
                    onClick={() => void handleTestGist()}
                  >
                    {testing ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      '测试连通与备份检测'
                    )}
                  </Button>
                  {testOkMsg && (
                    <div className="flex min-w-0 items-center gap-1.5 text-[11px] text-emerald-400">
                      <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
                      <span className="truncate">{testOkMsg}</span>
                    </div>
                  )}
                </div>

                {needRemoteMasterPw && (
                  <div className="space-y-1.5 rounded-lg border border-amber-500/40 bg-amber-500/10 p-3">
                    <label className="text-xs font-medium text-amber-200">
                      请输入该云端保险库的主密码（用于验证并合并本地与云端数据）*
                    </label>
                    <Input
                      type="password"
                      value={remoteMasterPw}
                      onChange={(e) => setRemoteMasterPw(e.target.value)}
                      placeholder="输入创建该云端保险库时设置的主密码"
                      className="font-mono text-xs"
                      autoFocus
                      required
                    />
                  </div>
                )}

                <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-3 text-[11px] leading-relaxed text-slate-400">
                  <div className="flex items-center gap-1.5 font-medium text-cyan-400">
                    <ShieldCheck className="h-3.5 w-3.5" />
                    <span>零知识加密 + 私密 Gist 历史版本保护</span>
                  </div>
                  <p className="mt-1">
                    保险库在本地通过 <strong>AES-256-GCM</strong> 加密后再写入私密代码片段，云端仅存随机密文，且平台自带历史修订记录防误删；Token 使用系统凭据库（DPAPI / Keychain）加密存储。
                  </p>
                </div>

                <div className="flex justify-end gap-2 border-t border-slate-800 pt-3">
                  <Button type="button" variant="ghost" onClick={onClose}>
                    取消
                  </Button>
                  <Button type="submit" disabled={busy}>
                    {busy ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <GitBranch className="h-4 w-4" />
                    )}
                    {needRemoteMasterPw
                      ? '验证主密码并合并同步'
                      : '连接并开启加密同步'}
                  </Button>
                </div>
              </form>
            ) : providerTab === 'local-dir' ? (
              /* === LOCAL CLOUD FOLDER BIND FORM === */
              <form
                onSubmit={(e) => void handleLocalDirSubmit(e)}
                className="space-y-3.5"
              >
                <div className="rounded-lg border border-slate-800/90 bg-slate-950/60 px-3 py-2 text-[11px] leading-relaxed text-slate-300">
                  支持 <strong>夸克同步盘、百度网盘同步空间、阿里云盘、OneDrive、iCloud Drive、Dropbox、Syncthing</strong>。无需任何 API 审核或账号密码，只需将同步目录选入网盘客户端的本地同步文件夹即可，后台每 4 秒自动监听更新并无损合并网盘冲突副本。
                </div>

                {detectedCloudDirs.length > 0 && (
                  <div className="space-y-1.5">
                    <div className="text-[11px] font-medium text-slate-400">
                      已自动检测到本机云盘目录（点击一键填入）：
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {detectedCloudDirs.map((dir) => (
                        <button
                          key={dir.id}
                          type="button"
                          onClick={() => {
                            setLocalDirPath(dir.suggestedPath);
                            setError(null);
                            void handleTestLocalDir(dir.suggestedPath);
                          }}
                          title={dir.suggestedPath}
                          className="inline-flex items-center gap-1.5 rounded-md border border-slate-700 bg-slate-900/80 px-2.5 py-1 text-[11px] text-slate-200 transition-colors hover:border-cyan-500/60 hover:text-cyan-300"
                        >
                          <FolderOpen className="h-3 w-3 text-cyan-400" />
                          <span>{dir.label}</span>
                          {dir.hasExistingVault && (
                            <span className="rounded bg-emerald-500/20 px-1 py-0.5 text-[9px] text-emerald-300">
                              已有备份
                            </span>
                          )}
                        </button>
                      ))}
                    </div>
                  </div>
                )}

                <div className="space-y-1.5">
                  <label className="text-xs font-medium text-slate-300">
                    本地云盘同步目录路径 *
                  </label>
                  <div className="flex gap-2">
                    <Input
                      value={localDirPath}
                      onChange={(e) => {
                        setLocalDirPath(e.target.value);
                        setLocalDirHasVault(null);
                        setTestOkMsg(null);
                      }}
                      placeholder="例如: D:\夸克网盘\XiZiTerm 或 C:\Users\you\OneDrive\XiZiTerm"
                      className="font-mono text-xs"
                      required
                    />
                    <Button
                      type="button"
                      variant="secondary"
                      onClick={() => void handlePickLocalDir()}
                    >
                      <FolderOpen className="h-3.5 w-3.5" />
                      浏览...
                    </Button>
                  </div>
                  {localDirPath.trim() &&
                    localDirHasVault === false &&
                    !/[\\/]+xiziterm[\\/]*$/i.test(localDirPath.trim()) && (
                      <button
                        type="button"
                        onClick={() => {
                          const sep = localDirPath.includes('\\') ? '\\' : '/';
                          const next = `${localDirPath
                            .trim()
                            .replace(/[\\/]+$/, '')}${sep}XiZiTerm`;
                          setLocalDirPath(next);
                          void handleTestLocalDir(next);
                        }}
                        className="text-[11px] text-cyan-400 hover:text-cyan-300 hover:underline"
                      >
                        推荐：自动使用专属子目录「XiZiTerm」避免与其他网盘文件混放
                      </button>
                    )}
                </div>

                <div className="flex flex-wrap items-center justify-between gap-2">
                  <Button
                    type="button"
                    size="sm"
                    variant="secondary"
                    disabled={testing || !localDirPath.trim()}
                    onClick={() => void handleTestLocalDir()}
                  >
                    {testing ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      '测试目录读写与备份检测'
                    )}
                  </Button>
                  {testOkMsg && (
                    <div className="flex min-w-0 items-center gap-1.5 text-[11px] text-emerald-400">
                      <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
                      <span className="truncate">{testOkMsg}</span>
                    </div>
                  )}
                </div>

                {needRemoteMasterPw && (
                  <div className="space-y-1.5 rounded-lg border border-amber-500/40 bg-amber-500/10 p-3">
                    <label className="text-xs font-medium text-amber-200">
                      请输入该同步目录中加密备份的主密码（用于验证并合并本地数据）*
                    </label>
                    <Input
                      type="password"
                      value={remoteMasterPw}
                      onChange={(e) => setRemoteMasterPw(e.target.value)}
                      placeholder="输入创建该备份时设置的主密码"
                      className="font-mono text-xs"
                      autoFocus
                      required
                    />
                  </div>
                )}

                <div className="flex justify-end gap-2 border-t border-slate-800 pt-3">
                  <Button type="button" variant="ghost" onClick={onClose}>
                    取消
                  </Button>
                  <Button type="submit" disabled={busy}>
                    {busy ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <HardDrive className="h-4 w-4" />
                    )}
                    {needRemoteMasterPw
                      ? '验证主密码并合并同步'
                      : '绑定同步目录并开启自动同步'}
                  </Button>
                </div>
              </form>
            ) : providerTab === 'webdav' ? (
              /* === WEBDAV BIND FORM === */
              <form
                onSubmit={(e) => void handleWebdavSubmit(e)}
                className="space-y-3.5"
              >
                {/* Quick Provider Presets */}
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between">
                    <span className="text-xs font-medium text-slate-300">
                      快捷选择服务商模板
                    </span>
                    <button
                      type="button"
                      onClick={onOpenGuide}
                      className="inline-flex items-center gap-1 text-[11px] text-cyan-400 hover:text-cyan-300"
                    >
                      <BookOpen className="h-3 w-3" />
                      查看配置说明
                    </button>
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {WEBDAV_PRESETS.map((preset) => (
                      <button
                        key={preset.id}
                        type="button"
                        onClick={() => {
                          setWebdavPreset(preset.id);
                          setWebdavUrl(preset.url);
                          setTestOkMsg(null);
                          setError(null);
                        }}
                        className={`rounded-md border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                          webdavPreset === preset.id
                            ? 'border-cyan-500/60 bg-cyan-500/15 text-cyan-300'
                            : 'border-slate-800 bg-slate-900/70 text-slate-400 hover:text-slate-200'
                        }`}
                      >
                        {preset.label}
                      </button>
                    ))}
                    <button
                      type="button"
                      onClick={() => {
                        setWebdavPreset('custom');
                        setTestOkMsg(null);
                      }}
                      className={`rounded-md border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                        webdavPreset === 'custom'
                          ? 'border-cyan-500/60 bg-cyan-500/15 text-cyan-300'
                          : 'border-slate-800 bg-slate-900/70 text-slate-400 hover:text-slate-200'
                      }`}
                    >
                      自定义 WebDAV
                    </button>
                  </div>
                  {activePresetHint && (
                    <p className="rounded-md border border-slate-800/90 bg-slate-950/60 px-2.5 py-1.5 text-[11px] leading-relaxed text-slate-400">
                      {activePresetHint}
                    </p>
                  )}
                </div>

                {/* WebDAV Endpoint + Remote Dir */}
                <div className="grid grid-cols-12 gap-2.5">
                  <div className="col-span-8 space-y-1">
                    <label className="text-xs font-medium text-slate-300">
                      WebDAV 服务器地址 (URL) *
                    </label>
                    <Input
                      value={webdavUrl}
                      onChange={(e) => {
                        setWebdavUrl(e.target.value);
                        setWebdavPreset('custom');
                      }}
                      placeholder="https://dav.jianguoyun.com/dav/"
                      className="font-mono text-xs"
                      required
                    />
                  </div>
                  <div className="col-span-4 space-y-1">
                    <label className="text-xs font-medium text-slate-300">
                      远程同步目录 *
                    </label>
                    <Input
                      value={webdavDir}
                      onChange={(e) => setWebdavDir(e.target.value)}
                      placeholder="/XiZiTerm"
                      className="font-mono text-xs"
                      required
                    />
                  </div>
                </div>

                {/* WebDAV Credentials */}
                <div className="grid grid-cols-2 gap-2.5">
                  <div className="space-y-1">
                    <label className="text-xs font-medium text-slate-300">
                      WebDAV 账号 / 邮箱 *
                    </label>
                    <Input
                      value={webdavUser}
                      onChange={(e) => setWebdavUser(e.target.value)}
                      placeholder="例如: your@email.com"
                      required
                    />
                  </div>
                  <div className="space-y-1">
                    <label className="text-xs font-medium text-slate-300">
                      应用专用密码 / WebDAV 密码 *
                    </label>
                    <div className="relative">
                      <Input
                        type={showWebdavPass ? 'text' : 'password'}
                        value={webdavPass}
                        onChange={(e) => setWebdavPass(e.target.value)}
                        placeholder="输入 WebDAV 应用密码"
                        className="pr-8 font-mono text-xs"
                        required
                      />
                      <button
                        type="button"
                        onClick={() => setShowWebdavPass((v) => !v)}
                        className="absolute right-2 top-1/2 -translate-y-1/2 text-slate-400 hover:text-slate-200"
                        tabIndex={-1}
                      >
                        {showWebdavPass ? (
                          <EyeOff className="h-3.5 w-3.5" />
                        ) : (
                          <Eye className="h-3.5 w-3.5" />
                        )}
                      </button>
                    </div>
                  </div>
                </div>

                {/* Test Connection Button & Status */}
                <div className="space-y-2">
                  <div className="flex items-center justify-between gap-2">
                    <Button
                      type="button"
                      size="sm"
                      variant="secondary"
                      disabled={
                        testing ||
                        !webdavUrl.trim() ||
                        !webdavUser.trim() ||
                        !webdavPass
                      }
                      onClick={() => void runWebdavTest()}
                    >
                      {testing ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        '测试 WebDAV 连通性'
                      )}
                    </Button>
                    {testOkMsg && (
                      <div className="flex min-w-0 items-center gap-1.5 truncate text-[11px] text-emerald-400">
                        <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
                        <span className="truncate">{testOkMsg}</span>
                      </div>
                    )}
                  </div>

                  {shareWarnMsg && (
                    <div className="space-y-2 rounded-lg border border-amber-500/40 bg-amber-500/10 p-2.5 text-[11px] text-amber-200">
                      <div>{shareWarnMsg}</div>
                      {detectedShares.length > 0 && (
                        <div className="flex flex-wrap gap-1.5">
                          {detectedShares.map((share) => {
                            const nextDir = `/${share}/XiZiTerm`;
                            return (
                              <button
                                key={share}
                                type="button"
                                onClick={() => {
                                  setWebdavDir(nextDir);
                                  void runWebdavTest(nextDir);
                                }}
                                className="rounded border border-amber-400/40 bg-slate-950/70 px-2 py-0.5 font-mono text-[11px] text-cyan-300 transition-colors hover:border-cyan-400 hover:bg-cyan-500/20"
                              >
                                {nextDir}
                              </button>
                            );
                          })}
                        </div>
                      )}
                    </div>
                  )}
                </div>

                {/* Conditional Remote Master Password Input for Existing Remote Vault */}
                {needRemoteMasterPw && (
                  <div className="space-y-1.5 rounded-lg border border-amber-500/40 bg-amber-500/10 p-3">
                    <label className="text-xs font-medium text-amber-200">
                      请输入该云端保险库的主密码（用于验证并合并本地与云端数据）*
                    </label>
                    <Input
                      type="password"
                      value={remoteMasterPw}
                      onChange={(e) => setRemoteMasterPw(e.target.value)}
                      placeholder="输入创建该云端保险库时设置的主密码"
                      className="font-mono text-xs"
                      autoFocus
                      required
                    />
                  </div>
                )}

                <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-3 text-[11px] leading-relaxed text-slate-400">
                  <div className="flex items-center gap-1.5 font-medium text-cyan-400">
                    <ShieldCheck className="h-3.5 w-3.5" />
                    <span>端到端零知识加密 · 网盘零明文</span>
                  </div>
                  <p className="mt-1">
                    所有主机密码、SSH 私钥、快捷命令均在本地使用主密码执行{' '}
                    <strong>AES-256-GCM</strong> 加密后打包为单个密文文件写入 WebDAV；坚果云 / 网盘服务商无法读取任何明文内容，WebDAV 密码在本地由系统安全凭据库加密保护。
                  </p>
                </div>

                <div className="flex justify-end gap-2 border-t border-slate-800 pt-3">
                  <Button type="button" variant="ghost" onClick={onClose}>
                    取消
                  </Button>
                  <Button type="submit" disabled={busy}>
                    {busy ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <FolderSync className="h-4 w-4" />
                    )}
                    {needRemoteMasterPw
                      ? '验证主密码并合并同步'
                      : '连接 WebDAV 并开启同步'}
                  </Button>
                </div>
              </form>
            ) : (
              /* === SELF-HOSTED VPS BIND FORM === */
              <form
                onSubmit={(e) => void handleSelfHostedSubmit(e)}
                className="space-y-3.5"
              >
                <div className="flex items-center justify-between rounded-lg border border-slate-800/90 bg-slate-950/60 px-3 py-2 text-xs">
                  <span className="text-slate-400">
                    还没部署 VPS 同步服务端？查看 Docker 指南或使用 SSH 一键部署
                  </span>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    onClick={onOpenGuide}
                    className="h-7 shrink-0 text-[11px]"
                  >
                    <BookOpen className="h-3.5 w-3.5 text-cyan-400" />
                    搭建指南 / 一键部署
                  </Button>
                </div>

                {/* Server URL + Test */}
                <div className="space-y-1.5">
                  <label className="text-xs font-medium text-slate-300">
                    自建 VPS 同步服务器地址 (URL) *
                  </label>
                  <div className="flex gap-2">
                    <Input
                      value={serverUrl}
                      onChange={(e) => setServerUrl(e.target.value)}
                      placeholder="https://sync.yourdomain.com 或 http://1.2.3.4:8787"
                      className="font-mono text-xs"
                      required
                    />
                    <Button
                      type="button"
                      variant="secondary"
                      disabled={testing || !serverUrl.trim()}
                      onClick={() => void handleTestSelfHosted()}
                    >
                      {testing ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        '测试连通'
                      )}
                    </Button>
                  </div>
                  {testOkMsg && (
                    <div className="flex items-center gap-1.5 text-[11px] text-emerald-400">
                      <CheckCircle2 className="h-3.5 w-3.5" />
                      <span>{testOkMsg}</span>
                    </div>
                  )}
                </div>

                {/* Auth Mode Switcher */}
                <div className="grid grid-cols-3 gap-1 rounded-lg border border-slate-800 bg-slate-950/70 p-1 text-xs">
                  <button
                    type="button"
                    onClick={() => {
                      setTab('register');
                      setError(null);
                      setNeedRemoteMasterPw(false);
                    }}
                    className={`flex items-center justify-center gap-1.5 rounded py-1.5 font-medium transition-colors ${
                      tab === 'register'
                        ? 'bg-cyan-500/20 text-cyan-300'
                        : 'text-slate-400 hover:text-slate-200'
                    }`}
                  >
                    <UserPlus className="h-3.5 w-3.5" />
                    首次注册
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setTab('login');
                      setError(null);
                      setNeedRemoteMasterPw(false);
                    }}
                    className={`flex items-center justify-center gap-1.5 rounded py-1.5 font-medium transition-colors ${
                      tab === 'login'
                        ? 'bg-cyan-500/20 text-cyan-300'
                        : 'text-slate-400 hover:text-slate-200'
                    }`}
                  >
                    <LogIn className="h-3.5 w-3.5" />
                    账号登录
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setTab('token');
                      setError(null);
                      setNeedRemoteMasterPw(false);
                    }}
                    className={`flex items-center justify-center gap-1.5 rounded py-1.5 font-medium transition-colors ${
                      tab === 'token'
                        ? 'bg-cyan-500/20 text-cyan-300'
                        : 'text-slate-400 hover:text-slate-200'
                    }`}
                  >
                    <KeyRound className="h-3.5 w-3.5" />
                    Token 绑定
                  </button>
                </div>

                {tab === 'token' ? (
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium text-slate-300">
                      认证 Bearer Token *
                    </label>
                    <Input
                      type="password"
                      value={tokenInput}
                      onChange={(e) => setTokenInput(e.target.value)}
                      placeholder="nt_..."
                      className="font-mono text-xs"
                      required
                    />
                  </div>
                ) : (
                  <>
                    <div className="grid grid-cols-2 gap-3">
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-slate-300">
                          VPS 同步用户名 *
                        </label>
                        <Input
                          value={username}
                          onChange={(e) => setUsername(e.target.value)}
                          placeholder="例如: admin"
                          required
                        />
                      </div>
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-slate-300">
                          VPS 登录密码 *
                        </label>
                        <Input
                          type="password"
                          value={password}
                          onChange={(e) => setPassword(e.target.value)}
                          placeholder="至少 6 位（与主密码隔离）"
                          required
                        />
                      </div>
                    </div>
                    {tab === 'register' && (
                      <div className="space-y-1">
                        <label className="text-xs font-medium text-slate-300">
                          注册邀请码（若服务端未设置可留空）
                        </label>
                        <Input
                          value={inviteCode}
                          onChange={(e) => setInviteCode(e.target.value)}
                          placeholder="可选 INVITE_CODE"
                          className="font-mono text-xs"
                        />
                      </div>
                    )}
                  </>
                )}

                {needRemoteMasterPw && (
                  <div className="space-y-1.5 rounded-lg border border-amber-500/40 bg-amber-500/10 p-3">
                    <label className="text-xs font-medium text-amber-200">
                      请输入该云端账号的主密码（用于验证并合并本地与云端数据）*
                    </label>
                    <Input
                      type="password"
                      value={remoteMasterPw}
                      onChange={(e) => setRemoteMasterPw(e.target.value)}
                      placeholder="输入云端保险库的主密码"
                      className="font-mono text-xs"
                      autoFocus
                      required
                    />
                  </div>
                )}

                <div className="rounded-lg border border-slate-800 bg-slate-950/60 p-3 text-[11px] leading-relaxed text-slate-400">
                  <div className="flex items-center gap-1.5 font-medium text-cyan-400">
                    <ShieldCheck className="h-3.5 w-3.5" />
                    <span>零知识端到端加密保障</span>
                  </div>
                  <p className="mt-1">
                    VPS 登录密码仅用于接口鉴权，绝不参与本地数据加密；你的主密码（Master Password）永远不会发送到服务器，VPS 数据库中仅存储 AES-256-GCM 密文与元数据。
                  </p>
                </div>

                <div className="flex justify-end gap-2 border-t border-slate-800 pt-3">
                  <Button type="button" variant="ghost" onClick={onClose}>
                    取消
                  </Button>
                  <Button type="submit" disabled={busy}>
                    {busy ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <Cloud className="h-4 w-4" />
                    )}
                    {tab === 'register'
                      ? '注册并首次加密上传'
                      : tab === 'login'
                        ? '登录并立即同步'
                        : '验证 Token 并同步'}
                  </Button>
                </div>
              </form>
            )}
          </>
        )}

        {syncMsg && (
          <div className="flex items-center gap-2 rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-300">
            <CheckCircle2 className="h-4 w-4 shrink-0" />
            <span>{syncMsg}</span>
          </div>
        )}

        {error && (
          <div className="flex items-center gap-2 rounded-md border border-rose-500/40 bg-rose-500/10 px-3 py-2 text-xs text-rose-300">
            <CloudOff className="h-4 w-4 shrink-0" />
            <span>{error}</span>
          </div>
        )}
      </div>
    </ModalDialog>
  );
}
