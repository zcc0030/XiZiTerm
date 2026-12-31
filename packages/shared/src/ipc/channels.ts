import type {
  HostConfig,
  HostGroup,
  HostGroupInput,
  HostInput,
  Snippet,
  SnippetInput,
  UserPreferences,
  VaultData,
  VaultStatus,
} from '../types/vault.js';
import type {
  LocalShellProfile,
  SshConnectRequest,
  SshConnectResult,
  SshDataEvent,
  SshResizePayload,
  SshStateEvent,
  SshTestConnectionRequest,
  SshTestConnectionResult,
} from '../types/ssh.js';
import type {
  SftpListResult,
  SftpReadTextResult,
  SftpTransferProgressEvent,
} from '../types/sftp.js';
import type {
  HostMetricsSnapshot,
  MonitorErrorEvent,
} from '../types/monitor.js';
import type {
  DetectedCloudFolder,
  SyncBindCredentials,
  SyncBindTokenPayload,
  SyncDeployLogEvent,
  SyncDeployTemplates,
  SyncGistBindPayload,
  SyncGistTestPayload,
  SyncGistTestResult,
  SyncLocalDirBindPayload,
  SyncLocalDirTestResult,
  SyncOneClickDeployPayload,
  SyncOneClickDeployResult,
  SyncRestorePayload,
  SyncRunResult,
  SyncStatusInfo,
  SyncWebDavBindPayload,
  SyncWebDavTestPayload,
  SyncWebDavTestResult,
} from '../types/sync.js';
import type {
  AppRuntimeInfo,
  AppUpdateCheckResult,
  AppUpdateProgressEvent,
} from '../types/updater.js';

export const IPC_CHANNELS = {
  VAULT_STATUS: 'vault:status',
  VAULT_INIT: 'vault:init',
  VAULT_UNLOCK: 'vault:unlock',
  VAULT_LOCK: 'vault:lock',
  VAULT_LOGOUT: 'vault:logout',
  VAULT_SELECT_ACCOUNT: 'vault:select-account',
  VAULT_RENAME_ACCOUNT: 'vault:rename-account',
  VAULT_DELETE_ACCOUNT: 'vault:delete-account',
  VAULT_GET_DATA: 'vault:get-data',
  VAULT_SAVE_GROUP: 'vault:save-group',
  VAULT_DELETE_GROUP: 'vault:delete-group',
  VAULT_SAVE_HOST: 'vault:save-host',
  VAULT_DELETE_HOST: 'vault:delete-host',
  VAULT_SAVE_SNIPPET: 'vault:save-snippet',
  VAULT_DELETE_SNIPPET: 'vault:delete-snippet',
  VAULT_UPDATE_PREFERENCES: 'vault:update-preferences',
  DIALOG_OPEN_KEY_FILE: 'dialog:open-key-file',
  SSH_CONNECT: 'ssh:connect',
  SSH_TEST_CONNECTION: 'ssh:test-connection',
  LOCAL_LIST_SHELLS: 'local:list-shells',
  SSH_WRITE: 'ssh:write',
  SSH_RESIZE: 'ssh:resize',
  SSH_DISCONNECT: 'ssh:disconnect',
  SSH_DATA: 'ssh:data',
  SSH_STATE: 'ssh:state',
  SFTP_LIST: 'sftp:list',
  SFTP_MKDIR: 'sftp:mkdir',
  SFTP_CREATE_FILE: 'sftp:create-file',
  SFTP_RENAME: 'sftp:rename',
  SFTP_DELETE: 'sftp:delete',
  SFTP_CHMOD: 'sftp:chmod',
  SFTP_UPLOAD_PICK: 'sftp:upload-pick',
  SFTP_UPLOAD_PATHS: 'sftp:upload-paths',
  SFTP_DOWNLOAD: 'sftp:download',
  SFTP_READ_TEXT: 'sftp:read-text',
  SFTP_WRITE_TEXT: 'sftp:write-text',
  SFTP_TRANSFER_PROGRESS: 'sftp:transfer-progress',
  MONITOR_START: 'monitor:start',
  MONITOR_STOP: 'monitor:stop',
  MONITOR_SAMPLE: 'monitor:sample',
  MONITOR_ERROR: 'monitor:error',
  SYNC_STATUS: 'sync:status',
  SYNC_TEST_SERVER: 'sync:test-server',
  SYNC_REGISTER: 'sync:register',
  SYNC_LOGIN: 'sync:login',
  SYNC_BIND_TOKEN: 'sync:bind-token',
  SYNC_TEST_WEBDAV: 'sync:test-webdav',
  SYNC_BIND_WEBDAV: 'sync:bind-webdav',
  SYNC_TEST_GIST: 'sync:test-gist',
  SYNC_BIND_GIST: 'sync:bind-gist',
  SYNC_DETECT_LOCAL_CLOUD_DIRS: 'sync:detect-local-cloud-dirs',
  SYNC_PICK_LOCAL_DIR: 'sync:pick-local-dir',
  SYNC_TEST_LOCAL_DIR: 'sync:test-local-dir',
  SYNC_BIND_LOCAL_DIR: 'sync:bind-local-dir',
  SYNC_TOGGLE_TARGET: 'sync:toggle-target',
  SYNC_REMOVE_TARGET: 'sync:remove-target',
  SYNC_NOW: 'sync:now',
  SYNC_UPDATE_OPTIONS: 'sync:update-options',
  SYNC_GET_TOKEN: 'sync:get-token',
  SYNC_DISCONNECT: 'sync:disconnect',
  SYNC_RESTORE_VAULT: 'sync:restore-vault',
  SYNC_STATE_EVENT: 'sync:state-event',
  SYNC_GET_DEPLOY_TEMPLATES: 'sync:get-deploy-templates',
  SYNC_EXPORT_DEPLOY_BUNDLE: 'sync:export-deploy-bundle',
  SYNC_ONE_CLICK_DEPLOY: 'sync:one-click-deploy',
  SYNC_DEPLOY_LOG: 'sync:deploy-log',
  APP_UPDATE_PROGRESS: 'app:update-progress',
} as const;

export interface ActionResult<T = void> {
  ok: boolean;
  data?: T;
  error?: string;
}

export interface XiZiTermApi {
  vault: {
    getStatus: () => Promise<VaultStatus>;
    initialize: (
      masterPassword: string,
      accountName?: string
    ) => Promise<ActionResult<VaultData>>;
    unlock: (
      masterPassword: string,
      accountId?: string
    ) => Promise<ActionResult<VaultData>>;
    lock: () => Promise<ActionResult>;
    logout: () => Promise<ActionResult<VaultStatus>>;
    selectAccount: (
      accountId: string | null
    ) => Promise<ActionResult<VaultStatus>>;
    renameAccount: (
      accountId: string,
      newName: string
    ) => Promise<ActionResult<VaultStatus>>;
    deleteAccount: (accountId: string) => Promise<ActionResult<VaultStatus>>;
    getData: () => Promise<ActionResult<VaultData>>;
    saveGroup: (input: HostGroupInput) => Promise<ActionResult<HostGroup>>;
    deleteGroup: (groupId: string) => Promise<ActionResult>;
    saveHost: (input: HostInput) => Promise<ActionResult<HostConfig>>;
    deleteHost: (hostId: string) => Promise<ActionResult>;
    saveSnippet: (input: SnippetInput) => Promise<ActionResult<Snippet>>;
    deleteSnippet: (snippetId: string) => Promise<ActionResult>;
    updatePreferences: (
      patch: Partial<
        Omit<
          UserPreferences,
          'id' | 'createdAt' | 'updatedAt' | 'deletedAt' | 'syncVersion'
        >
      >
    ) => Promise<ActionResult<UserPreferences>>;
  };
  dialog: {
    openPrivateKeyFile: () => Promise<
      ActionResult<{ filePath: string; content: string } | null>
    >;
  };
  ssh: {
    connect: (req: SshConnectRequest) => Promise<SshConnectResult>;
    testConnection: (
      req: SshTestConnectionRequest
    ) => Promise<SshTestConnectionResult>;
    listLocalShells: (refresh?: boolean) => Promise<LocalShellProfile[]>;
    write: (sessionId: string, data: string) => void;
    resize: (payload: SshResizePayload) => void;
    disconnect: (sessionId: string) => Promise<void>;
    onData: (listener: (event: SshDataEvent) => void) => () => void;
    onState: (listener: (event: SshStateEvent) => void) => () => void;
  };
  sftp: {
    list: (
      sessionId: string,
      remotePath?: string
    ) => Promise<ActionResult<SftpListResult>>;
    mkdir: (sessionId: string, remotePath: string) => Promise<ActionResult>;
    createFile: (
      sessionId: string,
      remotePath: string
    ) => Promise<ActionResult>;
    rename: (
      sessionId: string,
      oldPath: string,
      newPath: string
    ) => Promise<ActionResult>;
    deleteEntry: (
      sessionId: string,
      remotePath: string,
      isDirectory: boolean
    ) => Promise<ActionResult>;
    chmod: (
      sessionId: string,
      remotePath: string,
      octalMode: string
    ) => Promise<ActionResult>;
    uploadPick: (
      sessionId: string,
      remoteDir: string
    ) => Promise<ActionResult<{ uploadedCount: number }>>;
    uploadPaths: (
      sessionId: string,
      localPaths: string[],
      remoteDir: string
    ) => Promise<ActionResult<{ uploadedCount: number }>>;
    download: (
      sessionId: string,
      remotePath: string,
      suggestedName: string
    ) => Promise<ActionResult<{ localPath: string } | null>>;
    readText: (
      sessionId: string,
      remotePath: string
    ) => Promise<ActionResult<SftpReadTextResult>>;
    writeText: (
      sessionId: string,
      remotePath: string,
      content: string
    ) => Promise<ActionResult>;
    getPathForFile: (file: File) => string;
    onNativeFileDrop?: (
      listener: (event: {
        type: 'enter' | 'over' | 'leave' | 'drop';
        paths?: string[];
      }) => void
    ) => () => void;
    onTransferProgress: (
      listener: (event: SftpTransferProgressEvent) => void
    ) => () => void;
  };
  monitor: {
    start: (sessionId: string, intervalMs?: number) => Promise<ActionResult>;
    stop: (sessionId: string) => Promise<ActionResult>;
    onSample: (listener: (snapshot: HostMetricsSnapshot) => void) => () => void;
    onError: (listener: (event: MonitorErrorEvent) => void) => () => void;
  };
  sync: {
    getStatus: () => Promise<ActionResult<SyncStatusInfo>>;
    testServer: (
      serverUrl: string
    ) => Promise<ActionResult<{ version: string; timestamp: number }>>;
    register: (
      payload: SyncBindCredentials
    ) => Promise<ActionResult<SyncStatusInfo>>;
    login: (
      payload: SyncBindCredentials
    ) => Promise<ActionResult<SyncStatusInfo>>;
    bindToken: (
      payload: SyncBindTokenPayload
    ) => Promise<ActionResult<SyncStatusInfo>>;
    testWebdav: (
      payload: SyncWebDavTestPayload
    ) => Promise<ActionResult<SyncWebDavTestResult>>;
    bindWebdav: (
      payload: SyncWebDavBindPayload
    ) => Promise<ActionResult<SyncStatusInfo>>;
    testGist: (
      payload: SyncGistTestPayload
    ) => Promise<ActionResult<SyncGistTestResult>>;
    bindGist: (
      payload: SyncGistBindPayload
    ) => Promise<ActionResult<SyncStatusInfo>>;
    detectLocalCloudDirs: () => Promise<ActionResult<DetectedCloudFolder[]>>;
    pickLocalSyncDir: () => Promise<ActionResult<string | null>>;
    testLocalDir: (
      localDir: string
    ) => Promise<ActionResult<SyncLocalDirTestResult>>;
    bindLocalDir: (
      payload: SyncLocalDirBindPayload
    ) => Promise<ActionResult<SyncStatusInfo>>;
    toggleTarget: (
      targetId: string,
      enabled: boolean
    ) => Promise<ActionResult<SyncStatusInfo>>;
    removeTarget: (targetId: string) => Promise<ActionResult<SyncStatusInfo>>;
    syncNow: (options?: {
      forceFull?: boolean;
      targetId?: string;
    }) => Promise<ActionResult<SyncRunResult>>;
    updateOptions: (patch: {
      autoSyncOnUnlock?: boolean;
      autoPushOnChange?: boolean;
    }) => Promise<ActionResult<SyncStatusInfo>>;
    getToken: (targetId?: string) => Promise<ActionResult<string | null>>;
    disconnect: () => Promise<ActionResult<SyncStatusInfo>>;
    restoreVault: (
      payload: SyncRestorePayload
    ) => Promise<ActionResult<VaultData>>;
    onStateChanged: (
      listener: (event: {
        status: SyncStatusInfo;
        vaultUpdated: boolean;
      }) => void
    ) => () => void;
    getDeployTemplates: () => Promise<ActionResult<SyncDeployTemplates>>;
    exportDeployBundle: () => Promise<
      ActionResult<{ targetDir: string; fileCount: number } | null>
    >;
    oneClickDeploy: (
      payload: SyncOneClickDeployPayload
    ) => Promise<ActionResult<SyncOneClickDeployResult>>;
    onDeployLog: (listener: (event: SyncDeployLogEvent) => void) => () => void;
  };
  app: {
    getInfo: () => Promise<AppRuntimeInfo>;
    checkUpdate: () => Promise<ActionResult<AppUpdateCheckResult>>;
    installUpdate: () => Promise<ActionResult>;
    openExternalUrl: (url: string) => Promise<ActionResult>;
    onUpdateProgress: (
      listener: (event: AppUpdateProgressEvent) => void
    ) => () => void;
  };
}
