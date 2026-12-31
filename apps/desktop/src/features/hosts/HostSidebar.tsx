import * as React from 'react';
import {
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Cloud,
  CloudDownload,
  CloudOff,
  Columns2,
  Folder,
  FolderPlus,
  KeyRound,
  Laptop,
  Loader2,
  Lock,
  LogOut,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  Search,
  Server,
  Settings,
  Terminal,
  Trash2,
  User,
  Users,
} from 'lucide-react';
import type { HostConfig, HostGroup } from '@xiziterm/shared';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Badge } from '@/components/ui/badge';
import { useVaultStore } from '@/stores/vault.store';
import { useTerminalStore } from '@/stores/terminal.store';
import {
  FALLBACK_APP_VERSION,
  useAppInfoStore,
  type SettingsTabId,
} from '@/stores/app.store';

interface HostSidebarProps {
  collapsed: boolean;
  width: number;
  onToggleCollapse: () => void;
  onAddHost: (defaultGroupId?: string | null) => void;
  onEditHost: (host: HostConfig) => void;
  onOpenSettings: (tab?: SettingsTabId) => void;
  onOpenSyncSettings: () => void;
}

const GROUP_COLORS = [
  '#06b6d4',
  '#10b981',
  '#8b5cf6',
  '#f59e0b',
  '#ec4899',
  '#3b82f6',
];

export function HostSidebar({
  collapsed,
  width,
  onToggleCollapse,
  onAddHost,
  onEditHost,
  onOpenSettings,
  onOpenSyncSettings,
}: HostSidebarProps) {
  const vaultStatus = useVaultStore((s) => s.status);
  const groups = useVaultStore((s) => s.groups);
  const hosts = useVaultStore((s) => s.hosts);
  const syncStatus = useVaultStore((s) => s.syncStatus);
  const loadSyncStatus = useVaultStore((s) => s.loadSyncStatus);
  const refreshData = useVaultStore((s) => s.refreshData);
  const selectedGroupId = useVaultStore((s) => s.selectedGroupId);
  const searchQuery = useVaultStore((s) => s.searchQuery);
  const setSelectedGroupId = useVaultStore((s) => s.setSelectedGroupId);
  const setSearchQuery = useVaultStore((s) => s.setSearchQuery);
  const saveGroup = useVaultStore((s) => s.saveGroup);
  const deleteGroup = useVaultStore((s) => s.deleteGroup);
  const deleteHost = useVaultStore((s) => s.deleteHost);
  const lockVault = useVaultStore((s) => s.lockVault);
  const logoutVault = useVaultStore((s) => s.logoutVault);
  const selectAccount = useVaultStore((s) => s.selectAccount);
  const renameAccount = useVaultStore((s) => s.renameAccount);

  const openHostTab = useTerminalStore((s) => s.openHostTab);
  const openLocalTab = useTerminalStore((s) => s.openLocalTab);
  const localShells = useTerminalStore((s) => s.localShells);
  const preferredShellId = useTerminalStore((s) => s.preferredShellId);
  const loadLocalShells = useTerminalStore((s) => s.loadLocalShells);
  const setPreferredShellId = useTerminalStore((s) => s.setPreferredShellId);
  const activeTabId = useTerminalStore((s) => s.activeTabId);
  const tabs = useTerminalStore((s) => s.tabs);
  const splitPane = useTerminalStore((s) => s.splitPane);
  const splitLocalPane = useTerminalStore((s) => s.splitLocalPane);
  const resetAllTabs = useTerminalStore((s) => s.resetAll);
  const appInfo = useAppInfoStore((s) => s.info);
  const updateCheck = useAppInfoStore((s) => s.updateCheck);
  const versionText = appInfo?.version ?? FALLBACK_APP_VERSION;
  const hasNewUpdate = Boolean(updateCheck?.hasUpdate);

  const [creatingGroup, setCreatingGroup] = React.useState(false);
  const [newGroupName, setNewGroupName] = React.useState('');
  const [renamingGroup, setRenamingGroup] = React.useState<HostGroup | null>(null);
  const [renameText, setRenameText] = React.useState('');
  const [shellMenuOpen, setShellMenuOpen] = React.useState(false);
  const [refreshingShells, setRefreshingShells] = React.useState(false);
  const [accountMenuOpen, setAccountMenuOpen] = React.useState(false);
  const [renamingCurrentAccount, setRenamingCurrentAccount] =
    React.useState(false);
  const [accountRenameDraft, setAccountRenameDraft] = React.useState('');
  const [accountRenameError, setAccountRenameError] = React.useState<
    string | null
  >(null);

  React.useEffect(() => {
    void loadLocalShells();
  }, [loadLocalShells]);

  const defaultLocalShell = React.useMemo(() => {
    if (preferredShellId) {
      const found = localShells.find((s) => s.id === preferredShellId);
      if (found) return found;
    }
    return localShells[0];
  }, [localShells, preferredShellId]);

  const showLocalHost = React.useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return true;
    if (
      '本机终端 本地终端 local localhost terminal shell'.includes(q)
    ) {
      return true;
    }
    return localShells.some(
      (s) =>
        s.label.toLowerCase().includes(q) ||
        s.command.toLowerCase().includes(q) ||
        s.id.toLowerCase().includes(q)
    );
  }, [localShells, searchQuery]);

  const handleRefreshShells = async (e: React.MouseEvent) => {
    e.stopPropagation();
    setRefreshingShells(true);
    try {
      await loadLocalShells(true);
    } finally {
      setRefreshingShells(false);
    }
  };

  const activeTab = tabs.find((t) => t.tabId === activeTabId) ?? null;

  const filteredHosts = React.useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return hosts.filter((h) => {
      if (selectedGroupId === 'UNGROUPED' && h.groupId !== null) return false;
      if (
        selectedGroupId !== 'ALL' &&
        selectedGroupId !== 'UNGROUPED' &&
        h.groupId !== selectedGroupId
      ) {
        return false;
      }
      if (!q) return true;
      return (
        h.name.toLowerCase().includes(q) ||
        h.hostname.toLowerCase().includes(q) ||
        h.username.toLowerCase().includes(q) ||
        h.tags.some((t) => t.toLowerCase().includes(q))
      );
    });
  }, [hosts, selectedGroupId, searchQuery]);

  const handleCreateGroup = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newGroupName.trim();
    if (!trimmed) return;
    const color = GROUP_COLORS[groups.length % GROUP_COLORS.length];
    const res = await saveGroup({
      name: trimmed,
      parentId: null,
      color,
    });
    if (res.ok && res.data) {
      setSelectedGroupId(res.data.id);
      setNewGroupName('');
      setCreatingGroup(false);
    }
  };

  const handleRenameGroup = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!renamingGroup || !renameText.trim()) return;
    const res = await saveGroup({
      id: renamingGroup.id,
      name: renameText.trim(),
      parentId: renamingGroup.parentId,
      color: renamingGroup.color,
      sortOrder: renamingGroup.sortOrder,
    });
    if (res.ok) {
      setRenamingGroup(null);
      setRenameText('');
    }
  };

  const handleDeleteGroup = async (group: HostGroup) => {
    if (!window.confirm(`确定删除分组「${group.name}」？该分组下的主机将移至未分组。`)) {
      return;
    }
    await deleteGroup(group.id);
  };

  const handleDeleteHost = async (host: HostConfig) => {
    if (!window.confirm(`确定删除主机「${host.name}」(${host.hostname})？`)) {
      return;
    }
    await deleteHost(host.id);
  };

  const handleLock = async () => {
    resetAllTabs();
    await lockVault();
  };

  const handleLogoutToAccounts = async (
    intent: 'accounts' | 'create-local' | 'restore-cloud' = 'accounts'
  ) => {
    resetAllTabs();
    await logoutVault(intent);
  };

  const handleSwitchToAccount = async (targetAccountId: string) => {
    resetAllTabs();
    await selectAccount(targetAccountId);
  };

  const handleRenameCurrentAccount = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!vaultStatus?.activeAccountId) return;
    const trimmed = accountRenameDraft.trim();
    if (!trimmed) return;
    setAccountRenameError(null);
    const res = await renameAccount(vaultStatus.activeAccountId, trimmed);
    if (!res.ok) {
      setAccountRenameError(res.error ?? '重命名失败');
      return;
    }
    setRenamingCurrentAccount(false);
    setAccountRenameDraft('');
  };

  const handleQuickSync = async (e: React.MouseEvent) => {
    e.stopPropagation();
    if (!syncStatus?.enabled) {
      onOpenSyncSettings();
      return;
    }
    await window.xiziterm.sync.syncNow();
    await loadSyncStatus();
    await refreshData();
  };

  const isSyncing = syncStatus?.state === 'syncing';
  const isSyncError = syncStatus?.state === 'error';
  const isSyncEnabled = Boolean(syncStatus?.enabled);
  const enabledTargets = (syncStatus?.targets ?? []).filter((t) => t.enabled);
  const failedTargetsCount = enabledTargets.filter(
    (t) => t.state === 'error'
  ).length;
  const isPartialDegraded =
    isSyncEnabled &&
    enabledTargets.length > 1 &&
    failedTargetsCount > 0 &&
    failedTargetsCount < enabledTargets.length &&
    !isSyncing;
  const currentAccountName = vaultStatus?.activeAccountName ?? '默认账户';
  const savedAccounts = vaultStatus?.accounts ?? [];

  if (collapsed) {
    return (
      <aside className="flex h-full w-12 flex-col items-center justify-between border-r border-theme-border bg-theme-sidebar py-3">
        <div className="flex flex-col items-center gap-2">
          <button
            type="button"
            onClick={onToggleCollapse}
            title="展开侧边栏"
            className="flex h-8 w-8 items-center justify-center rounded-lg bg-theme-accent-soft text-theme-accent hover:opacity-90"
          >
            <ChevronRight className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={() => openLocalTab(defaultLocalShell)}
            title={`打开本机终端 (${defaultLocalShell?.label ?? '默认 Shell'})`}
            className="flex h-8 w-8 items-center justify-center rounded-lg border border-theme-online/35 bg-theme-online-soft text-theme-online hover:opacity-90"
          >
            <Laptop className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={() => onAddHost(null)}
            title="新建 SSH 主机"
            className="flex h-8 w-8 items-center justify-center rounded-lg text-theme-muted hover:bg-theme-hover hover:text-theme-primary"
          >
            <Plus className="h-4 w-4" />
          </button>
        </div>
        <div className="flex flex-col items-center gap-2">
          <button
            type="button"
            onClick={onOpenSyncSettings}
            title="自托管云同步设置"
            className={`flex h-8 w-8 items-center justify-center rounded-lg hover:bg-theme-hover ${
              isSyncError
                ? 'text-theme-error'
                : isSyncEnabled
                  ? 'text-theme-online'
                  : 'text-theme-muted hover:text-theme-primary'
            }`}
          >
            {isSyncing ? (
              <Loader2 className="h-4 w-4 animate-spin text-theme-accent" />
            ) : isSyncError ? (
              <CloudOff className="h-4 w-4" />
            ) : (
              <Cloud className="h-4 w-4" />
            )}
          </button>
          <button
            type="button"
            onClick={() =>
              onOpenSettings(hasNewUpdate ? 'update' : 'preferences')
            }
            title={
              hasNewUpdate
                ? `设置 · 发现新版本 v${updateCheck?.latestVersion}（当前 v${versionText}）`
                : `终端设置 · 关于与软件升级 (v${versionText})`
            }
            className="relative flex h-8 w-8 items-center justify-center rounded-lg text-theme-muted hover:bg-theme-hover hover:text-theme-primary"
          >
            <Settings className="h-4 w-4" />
            {hasNewUpdate && (
              <span className="absolute right-1.5 top-1.5 h-2 w-2 rounded-full bg-theme-online animate-pulse" />
            )}
          </button>
          <button
            type="button"
            onClick={() => void handleLogoutToAccounts('accounts')}
            title={`当前账户：${currentAccountName}（点击退出或切换其他账户）`}
            className="flex h-8 w-8 items-center justify-center rounded-lg text-theme-muted hover:bg-theme-hover hover:text-theme-accent"
          >
            <LogOut className="h-4 w-4" />
          </button>
          <button
            type="button"
            onClick={handleLock}
            title={`临时锁定账户「${currentAccountName}」`}
            className="flex h-8 w-8 items-center justify-center rounded-lg text-theme-muted hover:bg-theme-error-soft hover:text-theme-error"
          >
            <Lock className="h-4 w-4" />
          </button>
        </div>
      </aside>
    );
  }

  return (
    <aside
      style={{ width: `${width}px` }}
      className="flex h-full shrink-0 flex-col border-r border-theme-border bg-theme-sidebar"
    >
      {/* Brand Header */}
      <div className="flex items-center justify-between gap-1.5 border-b border-theme-border px-3 py-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-theme-accent/35 bg-theme-accent-soft text-theme-accent">
            <Terminal className="h-4 w-4" />
          </div>
          <div className="min-w-0">
            <div className="flex items-center gap-1.5">
              <span className="truncate text-sm font-bold tracking-tight text-theme-primary">
                XiZiTerm
              </span>
              <button
                type="button"
                onClick={() =>
                  onOpenSettings(hasNewUpdate ? 'update' : 'about')
                }
                title={
                  hasNewUpdate
                    ? `当前版本 v${versionText} · 发现新版本 v${updateCheck?.latestVersion}（点击立即升级）`
                    : `当前版本 v${versionText}${
                        appInfo?.installChannelLabel
                          ? ` · ${appInfo.installChannelLabel}`
                          : ''
                      }（点击查看关于或检查更新）`
                }
                className={`inline-flex shrink-0 items-center gap-1 whitespace-nowrap rounded border px-1.5 py-0.5 font-mono text-[10px] font-semibold leading-none transition-colors ${
                  hasNewUpdate
                    ? 'border-theme-online/55 bg-theme-online-soft text-theme-online hover:opacity-90'
                    : 'border-theme-accent/35 bg-theme-accent-soft/80 text-theme-accent hover:border-theme-accent/65'
                }`}
              >
                <span>v{versionText}</span>
                {hasNewUpdate && (
                  <span className="h-1.5 w-1.5 rounded-full bg-theme-online animate-pulse" />
                )}
              </button>
            </div>
            <div className="truncate text-[10px] text-theme-online">
              {hasNewUpdate
                ? `可升级至 v${updateCheck?.latestVersion}`
                : 'E2EE Vault Unlocked'}
            </div>
          </div>
        </div>
        <button
          type="button"
          onClick={onToggleCollapse}
          title="收起侧边栏"
          className="shrink-0 rounded-md p-1.5 text-theme-muted hover:bg-theme-hover hover:text-theme-primary"
        >
          <ChevronLeft className="h-4 w-4" />
        </button>
      </div>

      {/* Multi-Account Current Profile & Quick Switcher */}
      <div className="border-b border-theme-border px-3 py-2">
        <div className="flex items-center justify-between gap-2 rounded-lg border border-theme-border bg-theme-elevated/70 px-2.5 py-1.5">
          <button
            type="button"
            onClick={() => {
              setAccountMenuOpen((v) => !v);
              setAccountRenameError(null);
            }}
            className="flex min-w-0 flex-1 items-center gap-2 text-left"
            title="展开切换本地多账户、新建本地账户或从云端恢复其他账户"
          >
            <User className="h-3.5 w-3.5 shrink-0 text-theme-accent" />
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-1.5">
                <span className="truncate text-xs font-semibold text-theme-primary">
                  {currentAccountName}
                </span>
                {savedAccounts.length > 1 && width >= 240 && (
                  <span className="shrink-0 rounded bg-theme-accent-soft px-1.5 py-0.5 text-[9px] font-medium leading-none text-theme-accent">
                    {savedAccounts.length} 账户
                  </span>
                )}
              </div>
            </div>
            <ChevronDown
              className={`h-3.5 w-3.5 shrink-0 text-theme-muted transition-transform ${
                accountMenuOpen ? 'rotate-180' : ''
              }`}
            />
          </button>

          <button
            type="button"
            onClick={() => void handleLogoutToAccounts('accounts')}
            title="退出当前账户，返回多账户列表进行切换、新建或云端恢复"
            className="shrink-0 whitespace-nowrap rounded-md border border-theme-border/80 bg-theme-base/65 px-2.5 py-1 text-[11px] font-medium text-theme-muted transition-colors hover:border-theme-accent/50 hover:bg-theme-hover hover:text-theme-accent"
          >
            退出
          </button>
        </div>

        {accountMenuOpen && (
          <div className="mt-2 space-y-2 rounded-xl border border-theme-border bg-theme-base p-2.5 text-xs">
            <div className="flex items-center justify-between px-1 text-[10px] font-semibold uppercase tracking-wider text-theme-muted">
              <span>本机已存账户 ({savedAccounts.length})</span>
              {!renamingCurrentAccount && (
                <button
                  type="button"
                  onClick={() => {
                    setAccountRenameDraft(currentAccountName);
                    setRenamingCurrentAccount(true);
                    setAccountRenameError(null);
                  }}
                  className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-theme-accent hover:bg-theme-accent-soft/50"
                >
                  <Pencil className="h-2.5 w-2.5" />
                  改名
                </button>
              )}
            </div>

            {renamingCurrentAccount && (
              <form
                onSubmit={(e) => void handleRenameCurrentAccount(e)}
                className="space-y-1.5"
              >
                <Input
                  value={accountRenameDraft}
                  onChange={(e) => setAccountRenameDraft(e.target.value)}
                  placeholder="输入当前账户新名称"
                  className="h-7 text-xs"
                  autoFocus
                />
                <div className="grid grid-cols-2 gap-1.5">
                  <Button type="submit" size="sm" className="h-7 px-3">
                    保存
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    variant="secondary"
                    className="h-7 px-3"
                    onClick={() => setRenamingCurrentAccount(false)}
                  >
                    取消
                  </Button>
                </div>
                {accountRenameError && (
                  <p className="text-[10px] text-theme-error">
                    {accountRenameError}
                  </p>
                )}
              </form>
            )}

            <div className="max-h-36 space-y-1 overflow-y-auto">
              {savedAccounts.map((acc) => {
                const isCurrent = acc.id === vaultStatus?.activeAccountId;
                return (
                  <div
                    key={acc.id}
                    className={`flex items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 ${
                      isCurrent
                        ? 'bg-theme-accent-soft/65 text-theme-accent'
                        : 'text-theme-primary hover:bg-theme-hover'
                    }`}
                  >
                    <div className="min-w-0 flex-1">
                      <div className="truncate font-medium">{acc.name}</div>
                      <div className="truncate text-[10px] text-theme-muted">
                        {acc.syncEnabled
                          ? (acc.syncTargetCount ?? 0) > 1
                            ? `${acc.syncTargetCount} 端冗余 (${acc.syncUsername || '多云同步'})`
                            : acc.syncProvider === 'webdav'
                              ? 'WebDAV 同步'
                              : acc.syncProvider === 'gitee-gist'
                                ? 'Gitee 同步'
                                : acc.syncProvider === 'github-gist'
                                  ? 'GitHub 同步'
                                  : acc.syncProvider === 'local-dir'
                                    ? '云盘目录同步'
                                    : 'VPS 同步'
                          : '本地独立账户'}
                      </div>
                    </div>
                    {isCurrent ? (
                      <Badge variant="emerald" className="px-2 py-0.5">
                        当前
                      </Badge>
                    ) : (
                      <button
                        type="button"
                        onClick={() => void handleSwitchToAccount(acc.id)}
                        className="shrink-0 whitespace-nowrap rounded-md border border-theme-border bg-theme-elevated px-2.5 py-1 text-[11px] font-medium text-theme-primary transition-colors hover:border-theme-accent/60 hover:text-theme-accent"
                      >
                        切换
                      </button>
                    )}
                  </div>
                );
              })}
            </div>

            <div
              className={`grid gap-1.5 border-t border-theme-border pt-2 ${
                width < 260 ? 'grid-cols-1' : 'grid-cols-2'
              }`}
            >
              <button
                type="button"
                onClick={() => void handleLogoutToAccounts('create-local')}
                title="退出当前账户并在本机新建一个独立加密账户"
                className="inline-flex h-8 items-center justify-center gap-1.5 whitespace-nowrap rounded-md border border-theme-border bg-theme-elevated/75 px-3 text-xs font-medium text-theme-primary transition-colors hover:border-theme-accent/55 hover:bg-theme-hover hover:text-theme-accent"
              >
                <Plus className="h-3.5 w-3.5 shrink-0 text-theme-accent" />
                <span>
                  {width >= 310 || width < 260 ? '新建本地账户' : '新建本地'}
                </span>
              </button>
              <button
                type="button"
                onClick={() => void handleLogoutToAccounts('restore-cloud')}
                title="退出当前账户并从 WebDAV / VPS 恢复另一个独立账户"
                className="inline-flex h-8 items-center justify-center gap-1.5 whitespace-nowrap rounded-md border border-theme-border bg-theme-elevated/75 px-3 text-xs font-medium text-theme-primary transition-colors hover:border-theme-online/55 hover:bg-theme-hover hover:text-theme-online"
              >
                <CloudDownload className="h-3.5 w-3.5 shrink-0 text-theme-online" />
                <span>
                  {width >= 310 || width < 260 ? '恢复云端账户' : '云端恢复'}
                </span>
              </button>
            </div>

            <button
              type="button"
              onClick={() => void handleLogoutToAccounts('accounts')}
              title="进入完整的多账户管理页面，支持查看同步详情、改名与移除误建的本地账户"
              className="inline-flex h-8 w-full items-center justify-center gap-1.5 whitespace-nowrap rounded-md border border-theme-border bg-theme-elevated/45 px-3 text-xs font-medium text-theme-muted transition-colors hover:border-theme-accent/45 hover:bg-theme-hover hover:text-theme-primary"
            >
              <Users className="h-3.5 w-3.5 shrink-0" />
              <span>进入账户管理页</span>
            </button>
          </div>
        )}
      </div>

      {/* Search & New Host */}
      <div className="space-y-2 border-b border-theme-border p-3">
        <div className="relative">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-theme-muted" />
          <Input
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            placeholder="搜索主机、IP、标签..."
            className="h-8 pl-8 text-xs"
          />
        </div>
        <div className="flex gap-1.5">
          <Button
            size="sm"
            className="flex-1"
            onClick={() =>
              onAddHost(
                selectedGroupId !== 'ALL' && selectedGroupId !== 'UNGROUPED'
                  ? selectedGroupId
                  : null
              )
            }
          >
            <Plus className="h-3.5 w-3.5" />
            新建主机
          </Button>
          <Button
            size="sm"
            variant="secondary"
            onClick={() => setCreatingGroup((v) => !v)}
            title="新建分组"
          >
            <FolderPlus className="h-3.5 w-3.5" />
          </Button>
        </div>

        {creatingGroup && (
          <form onSubmit={handleCreateGroup} className="flex gap-1.5 pt-1">
            <Input
              value={newGroupName}
              onChange={(e) => setNewGroupName(e.target.value)}
              placeholder="输入新分组名称"
              className="h-7 text-xs"
              autoFocus
            />
            <Button type="submit" size="sm">
              确定
            </Button>
          </form>
        )}
      </div>

      {/* Groups Filter */}
      <div className="border-b border-theme-border px-2.5 py-2">
        <div className="mb-1 px-1.5 text-[10px] font-semibold uppercase tracking-wider text-theme-muted">
          分组 ({groups.length})
        </div>
        <div className="max-h-36 space-y-0.5 overflow-y-auto">
          <button
            type="button"
            onClick={() => setSelectedGroupId('ALL')}
            className={`flex w-full items-center justify-between rounded-md px-2 py-1.5 text-xs transition-colors ${
              selectedGroupId === 'ALL'
                ? 'bg-theme-accent-soft font-medium text-theme-accent'
                : 'text-theme-primary hover:bg-theme-hover'
            }`}
          >
            <span className="flex items-center gap-2">
              <Server className="h-3.5 w-3.5" />
              全部主机
            </span>
            <span className="text-[11px] text-theme-muted">{hosts.length}</span>
          </button>

          {groups.map((group) => {
            const count = hosts.filter((h) => h.groupId === group.id).length;
            const isRenaming = renamingGroup?.id === group.id;

            if (isRenaming) {
              return (
                <form
                  key={group.id}
                  onSubmit={handleRenameGroup}
                  className="flex items-center gap-1 px-1 py-0.5"
                >
                  <Input
                    value={renameText}
                    onChange={(e) => setRenameText(e.target.value)}
                    className="h-6 text-xs"
                    autoFocus
                    onBlur={() => setRenamingGroup(null)}
                  />
                </form>
              );
            }

            return (
              <div
                key={group.id}
                className={`group flex items-center justify-between rounded-md px-2 py-1.5 text-xs transition-colors ${
                  selectedGroupId === group.id
                    ? 'bg-theme-accent-soft font-medium text-theme-accent'
                    : 'text-theme-primary hover:bg-theme-hover'
                }`}
              >
                <button
                  type="button"
                  onClick={() => setSelectedGroupId(group.id)}
                  className="flex flex-1 items-center gap-2 truncate text-left"
                >
                  <Folder
                    className="h-3.5 w-3.5 shrink-0"
                    style={{ color: group.color }}
                  />
                  <span className="truncate">{group.name}</span>
                </button>
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    onClick={() => {
                      setRenamingGroup(group);
                      setRenameText(group.name);
                    }}
                    title="重命名分组"
                    className="hidden rounded p-0.5 text-theme-muted hover:text-theme-primary group-hover:inline-flex"
                  >
                    <Pencil className="h-3 w-3" />
                  </button>
                  <button
                    type="button"
                    onClick={() => handleDeleteGroup(group)}
                    title="删除分组"
                    className="hidden rounded p-0.5 text-theme-muted hover:text-theme-error group-hover:inline-flex"
                  >
                    <Trash2 className="h-3 w-3" />
                  </button>
                  <span className="min-w-[16px] text-right text-[11px] text-theme-muted">
                    {count}
                  </span>
                </div>
              </div>
            );
          })}

          {hosts.some((h) => h.groupId === null) && (
            <button
              type="button"
              onClick={() => setSelectedGroupId('UNGROUPED')}
              className={`flex w-full items-center justify-between rounded-md px-2 py-1.5 text-xs transition-colors ${
                selectedGroupId === 'UNGROUPED'
                  ? 'bg-theme-accent-soft font-medium text-theme-accent'
                  : 'text-theme-muted hover:bg-theme-hover'
              }`}
            >
              <span className="flex items-center gap-2">
                <Folder className="h-3.5 w-3.5 text-theme-muted" />
                未分组
              </span>
              <span className="text-[11px] text-theme-muted">
                {hosts.filter((h) => h.groupId === null).length}
              </span>
            </button>
          )}
        </div>
      </div>

      {/* Host List */}
      <div className="flex-1 overflow-y-auto px-2.5 py-2">
        {/* Built-in Default Local Host Card */}
        {showLocalHost && (
          <div className="mb-3">
            <div className="mb-1.5 px-1.5 text-[10px] font-semibold uppercase tracking-wider text-theme-muted">
              默认主机
            </div>
            <div
              onDoubleClick={() => openLocalTab(defaultLocalShell)}
              className="group cursor-pointer rounded-lg border border-theme-online/35 bg-theme-elevated/80 p-2.5 transition-all hover:border-theme-online/65 hover:bg-theme-elevated"
            >
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1.5">
                    <Laptop className="h-3.5 w-3.5 shrink-0 text-theme-online" />
                    <span className="truncate text-xs font-semibold text-theme-primary">
                      本机终端
                    </span>
                    <span className="shrink-0 rounded border border-theme-online/35 bg-theme-online-soft px-1.5 py-0.5 text-[10px] font-medium leading-none text-theme-online">
                      内置
                    </span>
                  </div>
                  <div className="mt-1 truncate font-mono text-[11px] text-theme-muted">
                    {defaultLocalShell
                      ? defaultLocalShell.label
                      : '自动检测系统终端...'}
                  </div>
                </div>

                <div className="flex shrink-0 items-center gap-0.5">
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      openLocalTab(defaultLocalShell);
                    }}
                    title="在新标签页启动默认本机终端"
                    className="rounded p-1 text-theme-online hover:bg-theme-online-soft"
                  >
                    <Play className="h-3.5 w-3.5" />
                  </button>
                  {activeTab && (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        splitLocalPane(
                          activeTab.tabId,
                          activeTab.activePaneId,
                          'horizontal',
                          defaultLocalShell
                        );
                      }}
                      title="在当前标签页右侧分屏启动本机终端"
                      className="rounded p-1 text-theme-muted hover:bg-theme-hover hover:text-theme-online"
                    >
                      <Columns2 className="h-3.5 w-3.5" />
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      setShellMenuOpen((v) => !v);
                    }}
                    title="展开/切换本机各类终端 (PowerShell / CMD / Bash / WSL / Zsh...)"
                    className={`rounded p-1 transition-colors ${
                      shellMenuOpen
                        ? 'bg-theme-accent-soft text-theme-accent'
                        : 'text-theme-muted hover:bg-theme-hover hover:text-theme-primary'
                    }`}
                  >
                    <ChevronDown
                      className={`h-3.5 w-3.5 transition-transform ${
                        shellMenuOpen ? 'rotate-180' : ''
                      }`}
                    />
                  </button>
                </div>
              </div>

              {shellMenuOpen && (
                <div
                  onDoubleClick={(e) => e.stopPropagation()}
                  className="mt-2.5 space-y-1 border-t border-theme-border/70 pt-2"
                >
                  <div className="flex items-center justify-between px-1 text-[10px] text-theme-muted">
                    <span>检测到可用终端 ({localShells.length})</span>
                    <button
                      type="button"
                      onClick={(e) => void handleRefreshShells(e)}
                      title="重新扫描系统已安装的终端"
                      className="inline-flex items-center gap-1 rounded px-1 py-0.5 hover:bg-theme-hover hover:text-theme-primary"
                    >
                      <RefreshCw
                        className={`h-2.5 w-2.5 ${
                          refreshingShells ? 'animate-spin text-theme-accent' : ''
                        }`}
                      />
                      刷新
                    </button>
                  </div>

                  {localShells.map((shell) => {
                    const isPreferred = defaultLocalShell?.id === shell.id;
                    return (
                      <div
                        key={shell.id}
                        onClick={(e) => {
                          e.stopPropagation();
                          openLocalTab(shell);
                        }}
                        title={`点击打开 ${shell.label}\n路径: ${shell.command}`}
                        className="group/shell flex items-center justify-between gap-1.5 rounded-md px-2 py-1.5 text-xs transition-colors hover:bg-theme-hover"
                      >
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate font-medium text-theme-primary">
                              {shell.label}
                            </span>
                          </div>
                        </div>

                        <div className="flex shrink-0 items-center gap-1">
                          {activeTab && (
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                splitLocalPane(
                                  activeTab.tabId,
                                  activeTab.activePaneId,
                                  'horizontal',
                                  shell
                                );
                              }}
                              title="右侧分屏打开此终端"
                              className="hidden rounded p-0.5 text-theme-muted hover:text-theme-online group-hover/shell:inline-flex"
                            >
                              <Columns2 className="h-3 w-3" />
                            </button>
                          )}
                          {isPreferred ? (
                            <span className="inline-flex items-center gap-0.5 rounded bg-theme-online-soft px-1.5 py-0.5 text-[10px] text-theme-online">
                              <Check className="h-2.5 w-2.5" />
                              默认
                            </span>
                          ) : (
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                setPreferredShellId(shell.id);
                              }}
                              title="设为双击默认启动的终端"
                              className="hidden rounded border border-theme-border bg-theme-base px-1.5 py-0.5 text-[10px] text-theme-muted hover:border-theme-accent/60 hover:text-theme-accent group-hover/shell:inline-flex"
                            >
                              设为默认
                            </button>
                          )}
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </div>
        )}

        <div className="mb-1.5 px-1.5 text-[10px] font-semibold uppercase tracking-wider text-theme-muted">
          远程 SSH 主机 ({filteredHosts.length})
        </div>

        {filteredHosts.length === 0 ? (
          <div className="mt-6 flex flex-col items-center px-4 text-center text-xs text-theme-muted">
            <Server className="mb-2 h-8 w-8 opacity-45" />
            <p>暂无匹配的 SSH 主机</p>
            <p className="mt-1 text-[11px] opacity-80">
              点击上方「新建主机」添加服务器配置
            </p>
          </div>
        ) : (
          <div className="space-y-1.5">
            {filteredHosts.map((host) => (
              <div
                key={host.id}
                onDoubleClick={() => openHostTab(host)}
                className="group cursor-pointer rounded-lg border border-theme-border bg-theme-elevated/65 p-2.5 transition-all hover:border-theme-accent/55 hover:bg-theme-elevated"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5">
                      <span className="truncate text-xs font-semibold text-theme-primary">
                        {host.name}
                      </span>
                      {host.authType === 'privateKey' && (
                        <span title="SSH 私钥认证">
                          <KeyRound className="h-3 w-3 shrink-0 text-theme-warn" />
                        </span>
                      )}
                    </div>
                    <div className="mt-0.5 truncate font-mono text-[11px] text-theme-muted">
                      {host.username}@{host.hostname}:{host.port}
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-0.5 opacity-80 group-hover:opacity-100">
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        openHostTab(host);
                      }}
                      title="在新标签页连接"
                      className="rounded p-1 text-theme-accent hover:bg-theme-accent-soft"
                    >
                      <Play className="h-3.5 w-3.5" />
                    </button>
                    {activeTab && (
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          splitPane(
                            activeTab.tabId,
                            activeTab.activePaneId,
                            'horizontal',
                            host
                          );
                        }}
                        title="在当前标签页右侧分屏连接"
                        className="hidden rounded p-1 text-theme-muted hover:bg-theme-hover hover:text-theme-accent group-hover:inline-flex"
                      >
                        <Columns2 className="h-3.5 w-3.5" />
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        onEditHost(host);
                      }}
                      title="编辑主机"
                      className="hidden rounded p-1 text-theme-muted hover:bg-theme-hover hover:text-theme-primary group-hover:inline-flex"
                    >
                      <Pencil className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        void handleDeleteHost(host);
                      }}
                      title="删除主机"
                      className="hidden rounded p-1 text-theme-muted hover:bg-theme-error-soft hover:text-theme-error group-hover:inline-flex"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>

                {host.tags.length > 0 && (
                  <div className="mt-2 flex flex-wrap gap-1">
                    {host.tags.slice(0, 4).map((tag) => (
                      <Badge key={tag} variant="cyan">
                        {tag}
                      </Badge>
                    ))}
                  </div>
                )}
              </div>
            ))}
          </div>
        )}
      </div>

      {/* Cloud Sync Status Pill */}
      <div className="border-t border-theme-border px-2.5 pt-2">
        <div
          onClick={onOpenSyncSettings}
          role="button"
          tabIndex={0}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') onOpenSyncSettings();
          }}
          className={`flex cursor-pointer items-center justify-between gap-2 rounded-lg border px-2.5 py-1.5 text-xs transition-colors ${
            isSyncError
              ? 'border-theme-error/45 bg-theme-error-soft text-theme-error'
              : isPartialDegraded
                ? 'border-theme-warn/45 bg-theme-warn-soft text-theme-warn'
                : isSyncEnabled
                  ? 'border-theme-online/40 bg-theme-online-soft text-theme-online hover:border-theme-online/65'
                  : 'border-theme-border bg-theme-elevated/60 text-theme-muted hover:border-theme-accent/50 hover:text-theme-primary'
          }`}
        >
          <div className="flex min-w-0 items-center gap-2">
            {isSyncing ? (
              <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin text-theme-accent" />
            ) : isSyncError ? (
              <CloudOff className="h-3.5 w-3.5 shrink-0 text-theme-error" />
            ) : (
              <Cloud
                className={`h-3.5 w-3.5 shrink-0 ${
                  isPartialDegraded
                    ? 'text-theme-warn'
                    : isSyncEnabled
                      ? 'text-theme-online'
                      : 'text-theme-muted'
                }`}
              />
            )}
            <div className="min-w-0 truncate">
              <div className="truncate text-[11px] font-medium">
                {isSyncing
                  ? enabledTargets.length > 1
                    ? `多端冗余同步中 (${enabledTargets.length} 节点)...`
                    : 'E2EE 同步中...'
                  : isSyncError
                    ? enabledTargets.length > 1
                      ? `多端同步异常 (0/${enabledTargets.length})`
                      : '云同步异常'
                    : isPartialDegraded
                      ? `冗余同步 (${enabledTargets.length - failedTargetsCount}/${enabledTargets.length} 正常)`
                      : isSyncEnabled
                        ? enabledTargets.length > 1
                          ? `多端冗余已同步 (${enabledTargets.length} 节点)`
                          : `${
                              syncStatus?.provider === 'webdav'
                                ? 'WebDAV 已连接'
                                : syncStatus?.provider === 'gitee-gist'
                                  ? 'Gitee 云同步'
                                  : syncStatus?.provider === 'github-gist'
                                    ? 'GitHub 云同步'
                                    : syncStatus?.provider === 'local-dir'
                                      ? '云盘目录同步'
                                      : 'VPS 云同步'
                            }${syncStatus?.username ? ` (${syncStatus.username})` : ''}`
                        : '配置云同步 (Gitee / GitHub / 网盘 / VPS)'}
              </div>
            </div>
          </div>

          {isSyncEnabled && (
            <button
              type="button"
              onClick={(e) => void handleQuickSync(e)}
              disabled={isSyncing}
              title="立即同步"
              className="rounded p-1 text-theme-muted hover:bg-theme-hover hover:text-theme-accent disabled:opacity-40"
            >
              <RefreshCw
                className={`h-3 w-3 ${isSyncing ? 'animate-spin' : ''}`}
              />
            </button>
          )}
        </div>
      </div>

      {/* Footer Controls */}
      <div className="flex items-center justify-between gap-1 px-2 py-2">
        <button
          type="button"
          onClick={() => onOpenSettings('preferences')}
          title="打开设置（外观与终端 / 软件升级 / 关于本软件）"
          className="relative inline-flex h-7 shrink-0 items-center justify-center gap-1 whitespace-nowrap rounded-md px-2 text-xs font-medium text-theme-muted transition-colors hover:bg-theme-hover hover:text-theme-primary"
        >
          <Settings className="h-3.5 w-3.5 shrink-0" />
          <span>{width >= 295 ? '终端设置' : '设置'}</span>
          {hasNewUpdate && (
            <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-theme-online animate-pulse" />
          )}
        </button>
        <div className="flex min-w-0 items-center gap-1">
          <button
            type="button"
            onClick={() => void handleLogoutToAccounts('accounts')}
            title="退出当前账户，切换其他账户、新建账户或从云端恢复独立账户"
            className="inline-flex h-7 shrink-0 items-center justify-center gap-1 whitespace-nowrap rounded-md px-2 text-xs font-medium text-theme-muted transition-colors hover:bg-theme-hover hover:text-theme-accent"
          >
            <LogOut className="h-3.5 w-3.5 shrink-0" />
            <span>{width >= 260 ? '切换/退出' : '退出'}</span>
          </button>
          <button
            type="button"
            onClick={handleLock}
            title="临时锁定当前账户"
            className="inline-flex h-7 shrink-0 items-center justify-center gap-1 whitespace-nowrap rounded-md px-2 text-xs font-medium text-theme-muted transition-colors hover:bg-theme-error-soft hover:text-theme-error"
          >
            <Lock className="h-3.5 w-3.5 shrink-0" />
            <span>锁定</span>
          </button>
        </div>
      </div>
    </aside>
  );
}
