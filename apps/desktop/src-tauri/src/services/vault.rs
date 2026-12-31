use chrono::Local;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{Notify, RwLock};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::models::{
    default_target_name, CipherPayload, EncryptedEnvelope, HostConfig, HostGroup, HostGroupInput,
    HostInput, KdfParams, PreferencesPatch, Snippet, SnippetInput, SyncConfigMeta,
    SyncPushAcceptedItem, SyncTargetMeta, UserPreferences, VaultAccountInfo, VaultData,
    VaultItemsDisk, VaultMeta, VaultStatus, WebDavVaultBundle,
};
use crate::services::crypto::{
    create_default_kdf_params, create_key_check, decrypt_vault_item, derive_master_key,
    encrypt_vault_item, verify_key_check, EnvelopeMetaInput, SCHEMA_VERSION,
};

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

async fn file_exists(path: &Path) -> bool {
    tokio::fs::metadata(path).await.is_ok()
}

async fn read_json_file<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    if !file_exists(path).await {
        return Ok(None);
    }
    let text = tokio::fs::read_to_string(path)
        .await
        .map_err(|e| format!("读取文件失败 ({}): {e}", path.display()))?;
    let parsed = serde_json::from_str::<T>(&text)
        .map_err(|e| format!("解析 JSON 文件失败 ({}): {e}", path.display()))?;
    Ok(Some(parsed))
}

async fn atomic_write_json<T: Serialize>(path: &Path, data: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let tmp_path = path.with_extension(format!("tmp.{}", Uuid::new_v4()));
    let serialized =
        serde_json::to_string_pretty(data).map_err(|e| format!("序列化 JSON 失败: {e}"))?;
    tokio::fs::write(&tmp_path, serialized)
        .await
        .map_err(|e| format!("写入临时文件失败: {e}"))?;
    tokio::fs::rename(&tmp_path, path)
        .await
        .map_err(|e| format!("原子替换文件失败: {e}"))?;
    Ok(())
}

fn resolve_app_data_root() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config")
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VaultAccountEntryDisk {
    pub id: String,
    pub name: String,
    pub rel_dir: String,
    pub created_at: i64,
    pub last_used_at: i64,
    #[serde(default)]
    pub sync_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_target_count: Option<usize>,
}

impl VaultAccountEntryDisk {
    fn to_public_info(&self) -> VaultAccountInfo {
        VaultAccountInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            created_at: self.created_at,
            last_used_at: self.last_used_at,
            sync_enabled: self.sync_enabled,
            sync_provider: self.sync_provider.clone(),
            sync_username: self.sync_username.clone(),
            sync_target: self.sync_target.clone(),
            sync_target_count: self.sync_target_count,
        }
    }

    fn short_provider_label(provider: &str) -> &'static str {
        match provider {
            "gitee-gist" => "Gitee",
            "github-gist" => "GitHub",
            "local-dir" => "本地云盘",
            "webdav" => "WebDAV",
            _ => "VPS",
        }
    }

    fn format_single_target(t: &SyncTargetMeta) -> Option<String> {
        match t.provider.as_str() {
            "webdav" => {
                let dir = t.webdav_remote_dir.as_deref().unwrap_or("/XiZiTerm");
                Some(format!("{} ({dir})", t.server_url))
            }
            "gitee-gist" => Some(format!(
                "Gitee Gist · {}",
                t.gist_id.as_deref().unwrap_or(&t.server_url)
            )),
            "github-gist" => Some(format!(
                "GitHub Gist · {}",
                t.gist_id.as_deref().unwrap_or(&t.server_url)
            )),
            "local-dir" => {
                if t.server_url.is_empty() {
                    None
                } else {
                    Some(t.server_url.clone())
                }
            }
            _ => {
                if !t.server_url.is_empty() {
                    Some(t.server_url.clone())
                } else {
                    None
                }
            }
        }
    }

    fn apply_sync_meta(&mut self, sync: &SyncConfigMeta) {
        let enabled_targets: Vec<SyncTargetMeta> = sync
            .effective_targets()
            .into_iter()
            .filter(|t| t.enabled)
            .collect();

        if enabled_targets.is_empty() {
            self.sync_enabled = false;
            self.sync_provider = None;
            self.sync_username = None;
            self.sync_target = None;
            self.sync_target_count = None;
            return;
        }

        self.sync_enabled = true;
        self.sync_target_count = Some(enabled_targets.len());

        if enabled_targets.len() == 1 {
            let t = &enabled_targets[0];
            self.sync_provider = Some(t.provider.clone());
            self.sync_username = if t.username.trim().is_empty() {
                None
            } else {
                Some(t.username.trim().to_string())
            };
            self.sync_target = Self::format_single_target(t);
        } else {
            self.sync_provider = Some(enabled_targets[0].provider.clone());
            let mut short_labels: Vec<&str> = Vec::new();
            for t in &enabled_targets {
                let lbl = Self::short_provider_label(&t.provider);
                if !short_labels.contains(&lbl) {
                    short_labels.push(lbl);
                }
            }
            self.sync_username = Some(short_labels.join(" + "));
            let names = enabled_targets
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(" / ");
            self.sync_target = Some(format!("{} 端冗余同步：{names}", enabled_targets.len()));
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VaultAccountsRegistryDisk {
    pub version: u32,
    pub active_account_id: Option<String>,
    pub accounts: Vec<VaultAccountEntryDisk>,
}

impl Default for VaultAccountsRegistryDisk {
    fn default() -> Self {
        Self {
            version: 1,
            active_account_id: None,
            accounts: Vec::new(),
        }
    }
}

struct VaultInner {
    registry: Option<VaultAccountsRegistryDisk>,
    master_key: Option<[u8; 32]>,
    meta: Option<VaultMeta>,
    envelopes: HashMap<String, EncryptedEnvelope>,
    groups: HashMap<String, HostGroup>,
    hosts: HashMap<String, HostConfig>,
    snippets: HashMap<String, Snippet>,
    preferences: Option<UserPreferences>,
    migration_checked: bool,
}

#[derive(Clone)]
pub struct VaultService {
    app_root_dir: PathBuf,
    inner: Arc<RwLock<VaultInner>>,
    mutation_notify: Arc<Notify>,
}

pub struct SnapshotMergeOutcome {
    pub pulled_count: usize,
    pub conflict_count: usize,
    pub needs_push: bool,
}

pub struct SnapshotUploadPayload {
    pub items: HashMap<String, EncryptedEnvelope>,
    pub pushed_count: usize,
}

pub struct RemoteInitParams {
    pub account_name: Option<String>,
    pub master_password: String,
    pub kdf: KdfParams,
    pub key_check: CipherPayload,
    pub target_id: String,
    pub target_name: String,
    pub provider: String,
    pub server_url: String,
    pub username: String,
    pub webdav_remote_dir: Option<String>,
    pub gist_id: Option<String>,
    pub proxy_url: Option<String>,
}

pub struct SyncMetaPatch {
    pub enabled: Option<bool>,
    pub provider: Option<String>,
    pub server_url: Option<String>,
    pub username: Option<String>,
    pub webdav_remote_dir: Option<String>,
    pub webdav_last_etag: Option<Option<String>>,
    pub gist_id: Option<Option<String>>,
    pub proxy_url: Option<Option<String>>,
    pub last_server_seq: Option<i64>,
    pub last_synced_at: Option<Option<i64>>,
    pub auto_sync_on_unlock: Option<bool>,
    pub auto_push_on_change: Option<bool>,
}

impl Default for SyncMetaPatch {
    fn default() -> Self {
        Self {
            enabled: None,
            provider: None,
            server_url: None,
            username: None,
            webdav_remote_dir: None,
            webdav_last_etag: None,
            gist_id: None,
            proxy_url: None,
            last_server_seq: None,
            last_synced_at: None,
            auto_sync_on_unlock: None,
            auto_push_on_change: None,
        }
    }
}

impl VaultService {
    pub fn new() -> Self {
        Self::new_with_root(resolve_app_data_root().join("XiZiTerm"))
    }

    pub fn new_with_root(app_root_dir: PathBuf) -> Self {
        Self {
            app_root_dir,
            inner: Arc::new(RwLock::new(VaultInner {
                registry: None,
                master_key: None,
                meta: None,
                envelopes: HashMap::new(),
                groups: HashMap::new(),
                hosts: HashMap::new(),
                snippets: HashMap::new(),
                preferences: None,
                migration_checked: false,
            })),
            mutation_notify: Arc::new(Notify::new()),
        }
    }

    fn registry_path(&self) -> PathBuf {
        self.app_root_dir.join("accounts.json")
    }

    fn legacy_vault_dir(&self) -> PathBuf {
        self.app_root_dir.join("vault")
    }

    fn account_dir_for_rel(&self, rel_dir: &str) -> PathBuf {
        self.app_root_dir.join(rel_dir)
    }

    pub async fn active_vault_dir(&self) -> PathBuf {
        self.ensure_registry_loaded().await;
        let guard = self.inner.read().await;
        if let Some(ref reg) = guard.registry {
            if let Some(ref active_id) = reg.active_account_id {
                if let Some(acc) = reg.accounts.iter().find(|a| &a.id == active_id) {
                    return self.account_dir_for_rel(&acc.rel_dir);
                }
            }
        }
        self.legacy_vault_dir()
    }

    async fn active_meta_path(&self) -> PathBuf {
        self.active_vault_dir().await.join("vault.meta.json")
    }

    async fn active_items_path(&self) -> PathBuf {
        self.active_vault_dir().await.join("vault.items.enc.json")
    }

    pub fn mutation_notifier(&self) -> Arc<Notify> {
        self.mutation_notify.clone()
    }

    fn emit_local_mutation(&self) {
        self.mutation_notify.notify_waiters();
    }

    async fn ensure_legacy_vault_migrated(&self) {
        {
            let mut guard = self.inner.write().await;
            if guard.migration_checked {
                return;
            }
            guard.migration_checked = true;
        }

        let legacy_vault = self.legacy_vault_dir();
        if file_exists(&self.registry_path()).await
            || file_exists(&legacy_vault.join("vault.meta.json")).await
        {
            return;
        }

        let default_app_root = resolve_app_data_root().join("XiZiTerm");
        if self.app_root_dir != default_app_root {
            return;
        }

        let root = resolve_app_data_root();
        let candidates = [
            root.join("@xiziterm").join("desktop").join("vault"),
            root.join("xiziterm").join("vault"),
            root.join("@nexusterm").join("desktop").join("vault"),
            root.join("nexusterm").join("vault"),
            root.join("NexusTerm").join("vault"),
        ];

        for old_dir in candidates {
            let old_meta = old_dir.join("vault.meta.json");
            if file_exists(&old_meta).await {
                if tokio::fs::create_dir_all(&legacy_vault).await.is_ok() {
                    for filename in ["vault.meta.json", "vault.items.enc.json"] {
                        let src = old_dir.join(filename);
                        let dst = legacy_vault.join(filename);
                        if file_exists(&src).await {
                            let _ = tokio::fs::copy(&src, &dst).await;
                        }
                    }
                }
                return;
            }
        }
    }

    async fn ensure_registry_loaded(&self) {
        self.ensure_legacy_vault_migrated().await;

        {
            let guard = self.inner.read().await;
            if guard.registry.is_some() {
                return;
            }
        }

        let reg_path = self.registry_path();
        if let Ok(Some(mut disk_reg)) = read_json_file::<VaultAccountsRegistryDisk>(&reg_path).await
        {
            let mut valid_accounts = Vec::with_capacity(disk_reg.accounts.len());
            let mut dirty = false;

            for mut entry in disk_reg.accounts {
                let meta_file = self
                    .account_dir_for_rel(&entry.rel_dir)
                    .join("vault.meta.json");
                if file_exists(&meta_file).await {
                    if let Ok(Some(m)) = read_json_file::<VaultMeta>(&meta_file).await {
                        entry.apply_sync_meta(&m.sync);
                    }
                    valid_accounts.push(entry);
                } else {
                    dirty = true;
                }
            }

            if let Some(ref aid) = disk_reg.active_account_id {
                if !valid_accounts.iter().any(|a| &a.id == aid) {
                    disk_reg.active_account_id = None;
                    dirty = true;
                }
            }

            disk_reg.accounts = valid_accounts;
            if dirty {
                let _ = atomic_write_json(&reg_path, &disk_reg).await;
            }

            let mut guard = self.inner.write().await;
            if guard.registry.is_none() {
                guard.registry = Some(disk_reg);
            }
            return;
        }

        // No accounts.json yet: check if a v0.2.1 single-account vault exists in `vault/`
        let legacy_meta_path = self.legacy_vault_dir().join("vault.meta.json");
        if file_exists(&legacy_meta_path).await {
            if let Ok(Some(meta)) = read_json_file::<VaultMeta>(&legacy_meta_path).await {
                let initial_name = if meta.sync.enabled && !meta.sync.username.trim().is_empty() {
                    meta.sync.username.trim().to_string()
                } else {
                    "默认账户".to_string()
                };
                let mut entry = VaultAccountEntryDisk {
                    id: "default".to_string(),
                    name: initial_name,
                    rel_dir: "vault".to_string(),
                    created_at: meta.created_at,
                    last_used_at: now_ms(),
                    sync_enabled: false,
                    sync_provider: None,
                    sync_username: None,
                    sync_target: None,
                    sync_target_count: None,
                };
                entry.apply_sync_meta(&meta.sync);

                let migrated_reg = VaultAccountsRegistryDisk {
                    version: 1,
                    active_account_id: Some("default".to_string()),
                    accounts: vec![entry],
                };
                let _ = atomic_write_json(&reg_path, &migrated_reg).await;

                let mut guard = self.inner.write().await;
                if guard.registry.is_none() {
                    guard.registry = Some(migrated_reg);
                }
                return;
            }
        }

        let mut guard = self.inner.write().await;
        if guard.registry.is_none() {
            guard.registry = Some(VaultAccountsRegistryDisk::default());
        }
    }

    fn validate_or_resolve_name(
        existing: &[VaultAccountEntryDisk],
        explicit_name: Option<&str>,
        fallback_name: &str,
        ignore_id: Option<&str>,
    ) -> Result<String, String> {
        let is_taken = |candidate: &str| -> bool {
            let lower = candidate.to_lowercase();
            existing.iter().any(|a| {
                Some(a.id.as_str()) != ignore_id && a.name.trim().to_lowercase() == lower
            })
        };

        if let Some(raw) = explicit_name.map(str::trim).filter(|s| !s.is_empty()) {
            let count = raw.chars().count();
            if count > 40 {
                return Err("账户名称请控制在 40 个字符以内".to_string());
            }
            if is_taken(raw) {
                return Err(format!(
                    "本机已存在同名账户「{raw}」，请使用其他账户名称加以区分"
                ));
            }
            return Ok(raw.to_string());
        }

        let base = {
            let fb = fallback_name.trim();
            if fb.is_empty() {
                "默认账户"
            } else {
                fb
            }
        };
        if !is_taken(base) {
            return Ok(base.to_string());
        }
        for idx in 2..=99 {
            let candidate = format!("{base} ({idx})");
            if !is_taken(&candidate) {
                return Ok(candidate);
            }
        }
        Ok(format!("{base}-{}", &Uuid::new_v4().to_string()[..6]))
    }

    pub async fn precheck_explicit_account_name(
        &self,
        explicit_name: Option<&str>,
    ) -> Result<(), String> {
        self.ensure_registry_loaded().await;
        if let Some(raw) = explicit_name.map(str::trim).filter(|s| !s.is_empty()) {
            let guard = self.inner.read().await;
            let accounts = guard
                .registry
                .as_ref()
                .map(|r| r.accounts.as_slice())
                .unwrap_or(&[]);
            Self::validate_or_resolve_name(accounts, Some(raw), raw, None)?;
        }
        Ok(())
    }

    pub async fn is_unlocked(&self) -> bool {
        self.inner.read().await.master_key.is_some()
    }

    pub async fn get_meta(&self) -> Option<VaultMeta> {
        let meta_path = self.active_meta_path().await;
        let mut guard = self.inner.write().await;
        let has_active = guard
            .registry
            .as_ref()
            .and_then(|r| r.active_account_id.as_ref())
            .is_some();
        if !has_active {
            return None;
        }
        if guard.meta.is_none() {
            if let Ok(Some(disk_meta)) = read_json_file::<VaultMeta>(&meta_path).await {
                guard.meta = Some(disk_meta);
            }
        }
        guard.meta.clone()
    }

    pub async fn get_status(&self) -> VaultStatus {
        self.ensure_registry_loaded().await;
        let active_dir = self.active_vault_dir().await;
        let meta_path = active_dir.join("vault.meta.json");

        let mut guard = self.inner.write().await;
        let reg = guard.registry.clone().unwrap_or_default();

        let mut accounts: Vec<VaultAccountInfo> =
            reg.accounts.iter().map(|a| a.to_public_info()).collect();
        accounts.sort_by(|a, b| {
            b.last_used_at
                .cmp(&a.last_used_at)
                .then_with(|| a.created_at.cmp(&b.created_at))
        });

        let active_account = reg
            .active_account_id
            .as_ref()
            .and_then(|id| reg.accounts.iter().find(|a| &a.id == id));
        let active_account_id = active_account.map(|a| a.id.clone());
        let active_account_name = active_account.map(|a| a.name.clone());

        if active_account_id.is_some() && guard.meta.is_none() && file_exists(&meta_path).await {
            if let Ok(Some(meta)) = read_json_file::<VaultMeta>(&meta_path).await {
                guard.meta = Some(meta);
            }
        } else if active_account_id.is_none() {
            guard.meta = None;
        }

        VaultStatus {
            initialized: !accounts.is_empty(),
            unlocked: guard.master_key.is_some() && active_account_id.is_some(),
            vault_dir: active_dir.to_string_lossy().to_string(),
            active_account_id,
            active_account_name,
            accounts,
            device_id: guard.meta.as_ref().map(|m| m.device_id.clone()),
            kdf_algorithm: guard.meta.as_ref().map(|m| m.kdf.algorithm.clone()),
            kdf_iterations: guard.meta.as_ref().map(|m| m.kdf.iterations),
        }
    }

    pub async fn initialize(
        &self,
        master_password: String,
        account_name: Option<String>,
    ) -> Result<VaultData, String> {
        if master_password.chars().count() < 6 {
            return Err("主密码长度至少为 6 个字符".to_string());
        }
        self.ensure_registry_loaded().await;

        let resolved_name = {
            let guard = self.inner.read().await;
            let accounts = guard
                .registry
                .as_ref()
                .map(|r| r.accounts.as_slice())
                .unwrap_or(&[]);
            let fallback = if accounts.is_empty() {
                "默认账户".to_string()
            } else {
                format!("本地账户 {}", accounts.len() + 1)
            };
            Self::validate_or_resolve_name(accounts, account_name.as_deref(), &fallback, None)?
        };

        self.lock().await;

        let account_id = Uuid::new_v4().to_string();
        let rel_dir = format!("accounts/{account_id}");
        let target_dir = self.account_dir_for_rel(&rel_dir);

        tokio::fs::create_dir_all(&target_dir)
            .await
            .map_err(|e| format!("创建账户保险库目录失败: {e}"))?;

        let kdf = create_default_kdf_params();
        let derived_key = derive_master_key(master_password, kdf.clone()).await?;
        let key_check = create_key_check(&derived_key)?;
        let now = now_ms();

        let meta = VaultMeta {
            schema_version: SCHEMA_VERSION,
            device_id: Uuid::new_v4().to_string(),
            created_at: now,
            kdf,
            key_check,
            sync: SyncConfigMeta {
                enabled: false,
                provider: None,
                server_url: String::new(),
                username: String::new(),
                webdav_remote_dir: None,
                webdav_last_etag: None,
                gist_id: None,
                proxy_url: None,
                last_server_seq: 0,
                last_synced_at: None,
                auto_sync_on_unlock: Some(true),
                auto_push_on_change: Some(true),
                targets: Vec::new(),
            },
        };

        let default_prefs = UserPreferences::default_with_time(now, 1);
        let prefs_env = encrypt_vault_item(
            &derived_key,
            "preferences",
            &default_prefs.id,
            &default_prefs,
            EnvelopeMetaInput {
                is_deleted: false,
                client_updated_at: now,
                dirty: Some(true),
                server_seq: None,
            },
        )?;

        let default_group = HostGroup {
            id: Uuid::new_v4().to_string(),
            name: "默认服务器".to_string(),
            parent_id: None,
            color: "#06b6d4".to_string(),
            sort_order: 0,
            created_at: now,
            updated_at: now,
            deleted_at: None,
            sync_version: 1,
        };
        let group_env = encrypt_vault_item(
            &derived_key,
            "group",
            &default_group.id,
            &default_group,
            EnvelopeMetaInput {
                is_deleted: false,
                client_updated_at: now,
                dirty: Some(true),
                server_seq: None,
            },
        )?;

        let mut envelopes = HashMap::new();
        envelopes.insert(default_prefs.id.clone(), prefs_env);
        envelopes.insert(default_group.id.clone(), group_env);

        atomic_write_json(&target_dir.join("vault.meta.json"), &meta).await?;
        atomic_write_json(
            &target_dir.join("vault.items.enc.json"),
            &VaultItemsDisk {
                schema_version: SCHEMA_VERSION,
                envelopes: envelopes.clone(),
            },
        )
        .await?;

        let next_reg = {
            let mut guard = self.inner.write().await;
            let reg = guard.registry.get_or_insert_with(Default::default);
            let entry = VaultAccountEntryDisk {
                id: account_id.clone(),
                name: resolved_name,
                rel_dir,
                created_at: now,
                last_used_at: now,
                sync_enabled: false,
                sync_provider: None,
                sync_username: None,
                sync_target: None,
                sync_target_count: None,
            };
            reg.accounts.push(entry);
            reg.active_account_id = Some(account_id);
            let reg_snapshot = reg.clone();

            guard.master_key = Some(derived_key);
            guard.meta = Some(meta);
            guard.envelopes = envelopes;
            guard.groups.clear();
            guard.groups.insert(default_group.id.clone(), default_group);
            guard.hosts.clear();
            guard.snippets.clear();
            guard.preferences = Some(default_prefs);
            reg_snapshot
        };

        atomic_write_json(&self.registry_path(), &next_reg).await?;
        self.get_active_data().await
    }

    pub async fn unlock(
        &self,
        master_password: String,
        account_id: Option<String>,
    ) -> Result<VaultData, String> {
        self.ensure_registry_loaded().await;

        let (target_id, target_rel_dir) = {
            let guard = self.inner.read().await;
            let reg = guard
                .registry
                .as_ref()
                .ok_or_else(|| "尚未初始化任何本地账户".to_string())?;
            let chosen_id = account_id
                .filter(|s| !s.trim().is_empty())
                .or_else(|| reg.active_account_id.clone())
                .ok_or_else(|| "请先选择要解锁的账户".to_string())?;
            let entry = reg
                .accounts
                .iter()
                .find(|a| a.id == chosen_id)
                .ok_or_else(|| "未找到指定的本地账户，请返回账户列表重新选择".to_string())?;
            (entry.id.clone(), entry.rel_dir.clone())
        };

        let target_dir = self.account_dir_for_rel(&target_rel_dir);
        let meta_path = target_dir.join("vault.meta.json");
        let items_path = target_dir.join("vault.items.enc.json");

        let meta = read_json_file::<VaultMeta>(&meta_path)
            .await?
            .ok_or_else(|| "未找到该账户的加密元数据文件".to_string())?;

        let mut derived_key = derive_master_key(master_password, meta.kdf.clone()).await?;
        if !verify_key_check(&derived_key, &meta.key_check) {
            derived_key.zeroize();
            return Err("主密码不正确，请重试".to_string());
        }

        let disk = read_json_file::<VaultItemsDisk>(&items_path).await?;
        let mut envelopes = disk.map(|d| d.envelopes).unwrap_or_default();

        let mut groups = HashMap::new();
        let mut hosts = HashMap::new();
        let mut snippets = HashMap::new();
        let mut preferences: Option<UserPreferences> = None;

        for env in envelopes.values() {
            match env.item_type.as_str() {
                "group" => {
                    let g: HostGroup = decrypt_vault_item(&derived_key, env)?;
                    groups.insert(g.id.clone(), g);
                }
                "host" => {
                    let h: HostConfig = decrypt_vault_item(&derived_key, env)?;
                    hosts.insert(h.id.clone(), h);
                }
                "snippet" => {
                    let s: Snippet = decrypt_vault_item(&derived_key, env)?;
                    snippets.insert(s.id.clone(), s);
                }
                "preferences" => {
                    let p: UserPreferences = decrypt_vault_item(&derived_key, env)?;
                    preferences = Some(p);
                }
                _ => {}
            }
        }

        let mut needs_persist = false;
        if preferences.is_none() {
            let now = now_ms();
            let default_prefs = UserPreferences::default_with_time(now, 1);
            let env = encrypt_vault_item(
                &derived_key,
                "preferences",
                &default_prefs.id,
                &default_prefs,
                EnvelopeMetaInput {
                    is_deleted: false,
                    client_updated_at: now,
                    dirty: Some(true),
                    server_seq: None,
                },
            )?;
            envelopes.insert(default_prefs.id.clone(), env);
            preferences = Some(default_prefs);
            needs_persist = true;
        }

        if needs_persist {
            atomic_write_json(
                &items_path,
                &VaultItemsDisk {
                    schema_version: SCHEMA_VERSION,
                    envelopes: envelopes.clone(),
                },
            )
            .await?;
        }

        let next_reg = {
            let mut guard = self.inner.write().await;
            if let Some(mut old_key) = guard.master_key.take() {
                old_key.zeroize();
            }
            let reg = guard.registry.get_or_insert_with(Default::default);
            reg.active_account_id = Some(target_id.clone());
            if let Some(acc) = reg.accounts.iter_mut().find(|a| a.id == target_id) {
                acc.last_used_at = now_ms();
                acc.apply_sync_meta(&meta.sync);
            }
            let reg_snapshot = reg.clone();

            guard.master_key = Some(derived_key);
            guard.meta = Some(meta);
            guard.envelopes = envelopes;
            guard.groups = groups;
            guard.hosts = hosts;
            guard.snippets = snippets;
            guard.preferences = preferences;
            reg_snapshot
        };

        atomic_write_json(&self.registry_path(), &next_reg).await?;
        self.get_active_data().await
    }

    pub async fn lock(&self) {
        let mut guard = self.inner.write().await;
        if let Some(mut key) = guard.master_key.take() {
            key.zeroize();
        }
        guard.meta = None;
        guard.groups.clear();
        guard.hosts.clear();
        guard.snippets.clear();
        guard.preferences = None;
        guard.envelopes.clear();
    }

    pub async fn logout(&self) -> Result<VaultStatus, String> {
        self.ensure_registry_loaded().await;
        self.lock().await;

        let next_reg = {
            let mut guard = self.inner.write().await;
            let reg = guard.registry.get_or_insert_with(Default::default);
            reg.active_account_id = None;
            reg.clone()
        };
        atomic_write_json(&self.registry_path(), &next_reg).await?;
        Ok(self.get_status().await)
    }

    pub async fn select_account(
        &self,
        account_id: Option<String>,
    ) -> Result<VaultStatus, String> {
        self.ensure_registry_loaded().await;
        self.lock().await;

        let next_reg = {
            let mut guard = self.inner.write().await;
            let reg = guard.registry.get_or_insert_with(Default::default);
            let normalized = account_id.filter(|s| !s.trim().is_empty());
            if let Some(ref aid) = normalized {
                if !reg.accounts.iter().any(|a| &a.id == aid) {
                    return Err("未找到所选账户".to_string());
                }
            }
            reg.active_account_id = normalized;
            reg.clone()
        };
        atomic_write_json(&self.registry_path(), &next_reg).await?;
        Ok(self.get_status().await)
    }

    pub async fn rename_account(
        &self,
        account_id: &str,
        new_name: String,
    ) -> Result<VaultStatus, String> {
        self.ensure_registry_loaded().await;
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err("账户名称不能为空".to_string());
        }

        let next_reg = {
            let mut guard = self.inner.write().await;
            let reg = guard.registry.get_or_insert_with(Default::default);
            let validated =
                Self::validate_or_resolve_name(&reg.accounts, Some(trimmed), trimmed, Some(account_id))?;
            let entry = reg
                .accounts
                .iter_mut()
                .find(|a| a.id == account_id)
                .ok_or_else(|| "未找到指定账户".to_string())?;
            entry.name = validated;
            reg.clone()
        };
        atomic_write_json(&self.registry_path(), &next_reg).await?;
        Ok(self.get_status().await)
    }

    pub async fn delete_account(&self, account_id: &str) -> Result<VaultStatus, String> {
        self.ensure_registry_loaded().await;

        let (removed_entry, was_active, next_reg) = {
            let mut guard = self.inner.write().await;
            let reg = guard.registry.get_or_insert_with(Default::default);
            let idx = reg
                .accounts
                .iter()
                .position(|a| a.id == account_id)
                .ok_or_else(|| "未找到要移除的本地账户".to_string())?;
            let removed = reg.accounts.remove(idx);
            let was_active = reg.active_account_id.as_deref() == Some(account_id);
            if was_active {
                reg.active_account_id = None;
            }
            (removed, was_active, reg.clone())
        };

        if was_active {
            self.lock().await;
        }

        atomic_write_json(&self.registry_path(), &next_reg).await?;

        let target_dir = self.account_dir_for_rel(&removed_entry.rel_dir);
        for fname in ["vault.meta.json", "vault.items.enc.json", "sync.secret.bin"] {
            let p = target_dir.join(fname);
            if file_exists(&p).await {
                let _ = tokio::fs::remove_file(&p).await;
            }
        }
        if removed_entry.rel_dir.starts_with("accounts/") && file_exists(&target_dir).await {
            let _ = tokio::fs::remove_dir_all(&target_dir).await;
        }

        Ok(self.get_status().await)
    }

    pub async fn get_active_data(&self) -> Result<VaultData, String> {
        let guard = self.inner.read().await;
        if guard.master_key.is_none() {
            return Err("保险库处于锁定状态，请先解锁".to_string());
        }

        let mut groups: Vec<HostGroup> = guard
            .groups
            .values()
            .filter(|g| g.deleted_at.is_none())
            .cloned()
            .collect();
        groups.sort_by(|a, b| a.sort_order.cmp(&b.sort_order).then_with(|| a.name.cmp(&b.name)));

        let mut hosts: Vec<HostConfig> = guard
            .hosts
            .values()
            .filter(|h| h.deleted_at.is_none())
            .cloned()
            .collect();
        hosts.sort_by(|a, b| a.name.cmp(&b.name));

        let mut snippets: Vec<Snippet> = guard
            .snippets
            .values()
            .filter(|s| s.deleted_at.is_none())
            .cloned()
            .collect();
        snippets.sort_by(|a, b| a.title.cmp(&b.title));

        let preferences = guard
            .preferences
            .clone()
            .unwrap_or_else(|| UserPreferences::default_with_time(now_ms(), 1));

        Ok(VaultData {
            groups,
            hosts,
            snippets,
            preferences,
        })
    }

    pub async fn get_host_by_id(&self, host_id: &str) -> Result<Option<HostConfig>, String> {
        let guard = self.inner.read().await;
        if guard.master_key.is_none() {
            return Err("保险库处于锁定状态，请先解锁".to_string());
        }
        Ok(guard
            .hosts
            .get(host_id)
            .filter(|h| h.deleted_at.is_none())
            .cloned())
    }

    async fn persist_envelopes(&self, envelopes: &HashMap<String, EncryptedEnvelope>) -> Result<(), String> {
        let items_path = self.active_items_path().await;
        atomic_write_json(
            &items_path,
            &VaultItemsDisk {
                schema_version: SCHEMA_VERSION,
                envelopes: envelopes.clone(),
            },
        )
        .await
    }

    pub async fn save_group(&self, input: HostGroupInput) -> Result<HostGroup, String> {
        let trimmed_name = input.name.trim().to_string();
        if trimmed_name.is_empty() {
            return Err("分组名称不能为空".to_string());
        }

        let now = now_ms();
        let (record, snapshot_envelopes) = {
            let mut guard = self.inner.write().await;
            let key = guard
                .master_key
                .ok_or_else(|| "保险库处于锁定状态，请先解锁".to_string())?;

            let existing = input.id.as_ref().and_then(|id| guard.groups.get(id)).cloned();
            let record = if let Some(ex) = existing {
                HostGroup {
                    id: ex.id,
                    name: trimmed_name,
                    parent_id: input.parent_id,
                    color: if input.color.trim().is_empty() {
                        ex.color
                    } else {
                        input.color
                    },
                    sort_order: input.sort_order.unwrap_or(ex.sort_order),
                    created_at: ex.created_at,
                    updated_at: now,
                    deleted_at: None,
                    sync_version: ex.sync_version + 1,
                }
            } else {
                HostGroup {
                    id: input
                        .id
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| Uuid::new_v4().to_string()),
                    name: trimmed_name,
                    parent_id: input.parent_id,
                    color: if input.color.trim().is_empty() {
                        "#06b6d4".to_string()
                    } else {
                        input.color
                    },
                    sort_order: input.sort_order.unwrap_or(guard.groups.len() as i32),
                    created_at: now,
                    updated_at: now,
                    deleted_at: None,
                    sync_version: 1,
                }
            };

            let prev_seq = guard.envelopes.get(&record.id).and_then(|e| e.server_seq);
            let env = encrypt_vault_item(
                &key,
                "group",
                &record.id,
                &record,
                EnvelopeMetaInput {
                    is_deleted: false,
                    client_updated_at: now,
                    dirty: Some(true),
                    server_seq: prev_seq,
                },
            )?;

            guard.groups.insert(record.id.clone(), record.clone());
            guard.envelopes.insert(record.id.clone(), env);
            (record, guard.envelopes.clone())
        };

        self.persist_envelopes(&snapshot_envelopes).await?;
        self.emit_local_mutation();
        Ok(record)
    }

    pub async fn delete_group(&self, group_id: &str) -> Result<(), String> {
        let now = now_ms();
        let snapshot_envelopes = {
            let mut guard = self.inner.write().await;
            let key = guard
                .master_key
                .ok_or_else(|| "保险库处于锁定状态，请先解锁".to_string())?;

            let Some(existing) = guard.groups.get(group_id).cloned() else {
                return Ok(());
            };

            let tombstone = HostGroup {
                deleted_at: Some(now),
                updated_at: now,
                sync_version: existing.sync_version + 1,
                ..existing
            };
            let prev_seq = guard.envelopes.get(group_id).and_then(|e| e.server_seq);
            let env = encrypt_vault_item(
                &key,
                "group",
                group_id,
                &tombstone,
                EnvelopeMetaInput {
                    is_deleted: true,
                    client_updated_at: now,
                    dirty: Some(true),
                    server_seq: prev_seq,
                },
            )?;
            guard.groups.insert(group_id.to_string(), tombstone);
            guard.envelopes.insert(group_id.to_string(), env);

            let affected_ids: Vec<String> = guard
                .hosts
                .values()
                .filter(|h| h.deleted_at.is_none() && h.group_id.as_deref() == Some(group_id))
                .map(|h| h.id.clone())
                .collect();

            for hid in affected_ids {
                if let Some(h) = guard.hosts.get(&hid).cloned() {
                    let updated = HostConfig {
                        group_id: None,
                        updated_at: now,
                        sync_version: h.sync_version + 1,
                        ..h
                    };
                    let h_seq = guard.envelopes.get(&hid).and_then(|e| e.server_seq);
                    let h_env = encrypt_vault_item(
                        &key,
                        "host",
                        &hid,
                        &updated,
                        EnvelopeMetaInput {
                            is_deleted: false,
                            client_updated_at: now,
                            dirty: Some(true),
                            server_seq: h_seq,
                        },
                    )?;
                    guard.hosts.insert(hid.clone(), updated);
                    guard.envelopes.insert(hid, h_env);
                }
            }

            guard.envelopes.clone()
        };

        self.persist_envelopes(&snapshot_envelopes).await?;
        self.emit_local_mutation();
        Ok(())
    }

    fn normalize_tags(tags: Vec<String>) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for t in tags {
            let trimmed = t.trim().to_string();
            if !trimmed.is_empty() && seen.insert(trimmed.clone()) {
                out.push(trimmed);
            }
        }
        out
    }

    pub async fn save_host(&self, input: HostInput) -> Result<HostConfig, String> {
        let name = input.name.trim().to_string();
        let hostname = input.hostname.trim().to_string();
        let username = input.username.trim().to_string();

        if name.is_empty() {
            return Err("主机别名不能为空".to_string());
        }
        if hostname.is_empty() {
            return Err("主机地址 (IP/域名) 不能为空".to_string());
        }
        if username.is_empty() {
            return Err("用户名不能为空".to_string());
        }
        if input.port < 1 || input.port > 65535 {
            return Err("端口必须是 1-65535 之间的整数".to_string());
        }
        let port = input.port as u16;
        let keep_alive = input.keep_alive_interval.max(0) as u64;
        let tags = Self::normalize_tags(input.tags);
        let is_password = input.auth_type == "password";

        let now = now_ms();
        let (record, snapshot_envelopes) = {
            let mut guard = self.inner.write().await;
            let key = guard
                .master_key
                .ok_or_else(|| "保险库处于锁定状态，请先解锁".to_string())?;

            let existing = input.id.as_ref().and_then(|id| guard.hosts.get(id)).cloned();
            let record = if let Some(ex) = existing {
                HostConfig {
                    id: ex.id,
                    group_id: input.group_id,
                    name,
                    hostname,
                    port,
                    username,
                    auth_type: input.auth_type,
                    password: if is_password {
                        Some(input.password.unwrap_or_default())
                    } else {
                        None
                    },
                    private_key: if !is_password {
                        Some(input.private_key.unwrap_or_default())
                    } else {
                        None
                    },
                    passphrase: if !is_password {
                        Some(input.passphrase.unwrap_or_default())
                    } else {
                        None
                    },
                    tags,
                    notes: input.notes,
                    keep_alive_interval: keep_alive,
                    created_at: ex.created_at,
                    updated_at: now,
                    deleted_at: None,
                    sync_version: ex.sync_version + 1,
                }
            } else {
                HostConfig {
                    id: input
                        .id
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| Uuid::new_v4().to_string()),
                    group_id: input.group_id,
                    name,
                    hostname,
                    port,
                    username,
                    auth_type: input.auth_type,
                    password: if is_password {
                        Some(input.password.unwrap_or_default())
                    } else {
                        None
                    },
                    private_key: if !is_password {
                        Some(input.private_key.unwrap_or_default())
                    } else {
                        None
                    },
                    passphrase: if !is_password {
                        Some(input.passphrase.unwrap_or_default())
                    } else {
                        None
                    },
                    tags,
                    notes: input.notes,
                    keep_alive_interval: keep_alive,
                    created_at: now,
                    updated_at: now,
                    deleted_at: None,
                    sync_version: 1,
                }
            };

            let prev_seq = guard.envelopes.get(&record.id).and_then(|e| e.server_seq);
            let env = encrypt_vault_item(
                &key,
                "host",
                &record.id,
                &record,
                EnvelopeMetaInput {
                    is_deleted: false,
                    client_updated_at: now,
                    dirty: Some(true),
                    server_seq: prev_seq,
                },
            )?;

            guard.hosts.insert(record.id.clone(), record.clone());
            guard.envelopes.insert(record.id.clone(), env);
            (record, guard.envelopes.clone())
        };

        self.persist_envelopes(&snapshot_envelopes).await?;
        self.emit_local_mutation();
        Ok(record)
    }

    pub async fn delete_host(&self, host_id: &str) -> Result<(), String> {
        let now = now_ms();
        let snapshot_envelopes = {
            let mut guard = self.inner.write().await;
            let key = guard
                .master_key
                .ok_or_else(|| "保险库处于锁定状态，请先解锁".to_string())?;
            let Some(existing) = guard.hosts.get(host_id).cloned() else {
                return Ok(());
            };
            let tombstone = HostConfig {
                deleted_at: Some(now),
                updated_at: now,
                sync_version: existing.sync_version + 1,
                ..existing
            };
            let prev_seq = guard.envelopes.get(host_id).and_then(|e| e.server_seq);
            let env = encrypt_vault_item(
                &key,
                "host",
                host_id,
                &tombstone,
                EnvelopeMetaInput {
                    is_deleted: true,
                    client_updated_at: now,
                    dirty: Some(true),
                    server_seq: prev_seq,
                },
            )?;
            guard.hosts.insert(host_id.to_string(), tombstone);
            guard.envelopes.insert(host_id.to_string(), env);
            guard.envelopes.clone()
        };

        self.persist_envelopes(&snapshot_envelopes).await?;
        self.emit_local_mutation();
        Ok(())
    }

    pub async fn save_snippet(&self, input: SnippetInput) -> Result<Snippet, String> {
        let title = input.title.trim().to_string();
        let command = input.command.replace("\r\n", "\n");
        let category = {
            let c = input.category.trim();
            if c.is_empty() {
                "常用命令".to_string()
            } else {
                c.to_string()
            }
        };

        if title.is_empty() {
            return Err("快捷命令标题不能为空".to_string());
        }
        if command.trim().is_empty() {
            return Err("命令内容不能为空".to_string());
        }

        let tags = Self::normalize_tags(input.tags);
        let description = input.description.trim().to_string();
        let now = now_ms();

        let (record, snapshot_envelopes) = {
            let mut guard = self.inner.write().await;
            let key = guard
                .master_key
                .ok_or_else(|| "保险库处于锁定状态，请先解锁".to_string())?;

            let existing = input.id.as_ref().and_then(|id| guard.snippets.get(id)).cloned();
            let record = if let Some(ex) = existing {
                Snippet {
                    id: ex.id,
                    title,
                    command,
                    category,
                    tags,
                    description,
                    created_at: ex.created_at,
                    updated_at: now,
                    deleted_at: None,
                    sync_version: ex.sync_version + 1,
                }
            } else {
                Snippet {
                    id: input
                        .id
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| Uuid::new_v4().to_string()),
                    title,
                    command,
                    category,
                    tags,
                    description,
                    created_at: now,
                    updated_at: now,
                    deleted_at: None,
                    sync_version: 1,
                }
            };

            let prev_seq = guard.envelopes.get(&record.id).and_then(|e| e.server_seq);
            let env = encrypt_vault_item(
                &key,
                "snippet",
                &record.id,
                &record,
                EnvelopeMetaInput {
                    is_deleted: false,
                    client_updated_at: now,
                    dirty: Some(true),
                    server_seq: prev_seq,
                },
            )?;

            guard.snippets.insert(record.id.clone(), record.clone());
            guard.envelopes.insert(record.id.clone(), env);
            (record, guard.envelopes.clone())
        };

        self.persist_envelopes(&snapshot_envelopes).await?;
        self.emit_local_mutation();
        Ok(record)
    }

    pub async fn delete_snippet(&self, snippet_id: &str) -> Result<(), String> {
        let now = now_ms();
        let snapshot_envelopes = {
            let mut guard = self.inner.write().await;
            let key = guard
                .master_key
                .ok_or_else(|| "保险库处于锁定状态，请先解锁".to_string())?;
            let Some(existing) = guard.snippets.get(snippet_id).cloned() else {
                return Ok(());
            };
            let tombstone = Snippet {
                deleted_at: Some(now),
                updated_at: now,
                sync_version: existing.sync_version + 1,
                ..existing
            };
            let prev_seq = guard.envelopes.get(snippet_id).and_then(|e| e.server_seq);
            let env = encrypt_vault_item(
                &key,
                "snippet",
                snippet_id,
                &tombstone,
                EnvelopeMetaInput {
                    is_deleted: true,
                    client_updated_at: now,
                    dirty: Some(true),
                    server_seq: prev_seq,
                },
            )?;
            guard.snippets.insert(snippet_id.to_string(), tombstone);
            guard.envelopes.insert(snippet_id.to_string(), env);
            guard.envelopes.clone()
        };

        self.persist_envelopes(&snapshot_envelopes).await?;
        self.emit_local_mutation();
        Ok(())
    }

    pub async fn update_preferences(&self, patch: PreferencesPatch) -> Result<UserPreferences, String> {
        let now = now_ms();
        let (next, snapshot_envelopes) = {
            let mut guard = self.inner.write().await;
            let key = guard
                .master_key
                .ok_or_else(|| "保险库处于锁定状态，请先解锁".to_string())?;

            let current = guard
                .preferences
                .clone()
                .unwrap_or_else(|| UserPreferences::default_with_time(now, 0));

            let next = UserPreferences {
                id: "preferences".to_string(),
                font_family: patch.font_family.unwrap_or(current.font_family),
                font_size: patch.font_size.unwrap_or(current.font_size),
                line_height: patch.line_height.unwrap_or(current.line_height),
                cursor_style: patch.cursor_style.unwrap_or(current.cursor_style),
                cursor_blink: patch.cursor_blink.unwrap_or(current.cursor_blink),
                copy_on_select: patch.copy_on_select.unwrap_or(current.copy_on_select),
                right_click_paste: patch.right_click_paste.unwrap_or(current.right_click_paste),
                right_click_action: patch.right_click_action.or(current.right_click_action),
                auto_reconnect_prompt: patch
                    .auto_reconnect_prompt
                    .unwrap_or(current.auto_reconnect_prompt),
                scrollback: patch.scrollback.unwrap_or(current.scrollback),
                created_at: current.created_at,
                updated_at: now,
                deleted_at: None,
                sync_version: current.sync_version + 1,
            };

            let prev_seq = guard.envelopes.get(&next.id).and_then(|e| e.server_seq);
            let env = encrypt_vault_item(
                &key,
                "preferences",
                &next.id,
                &next,
                EnvelopeMetaInput {
                    is_deleted: false,
                    client_updated_at: now,
                    dirty: Some(true),
                    server_seq: prev_seq,
                },
            )?;

            guard.preferences = Some(next.clone());
            guard.envelopes.insert(next.id.clone(), env);
            (next, guard.envelopes.clone())
        };

        self.persist_envelopes(&snapshot_envelopes).await?;
        self.emit_local_mutation();
        Ok(next)
    }

    // --- Cloud Sync Helpers ---

    pub async fn verify_master_key_against(&self, remote_key_check: &CipherPayload) -> Result<bool, String> {
        let guard = self.inner.read().await;
        let key = guard
            .master_key
            .ok_or_else(|| "保险库处于锁定状态，请先解锁".to_string())?;
        Ok(verify_key_check(&key, remote_key_check))
    }

    pub async fn get_pending_count(&self) -> usize {
        let guard = self.inner.read().await;
        if guard.master_key.is_none() {
            return 0;
        }
        guard
            .envelopes
            .values()
            .filter(|env| env.dirty != Some(false))
            .count()
    }

    pub async fn get_envelopes_for_push(&self, force_all: bool) -> Result<Vec<EncryptedEnvelope>, String> {
        let guard = self.inner.read().await;
        if guard.master_key.is_none() {
            return Err("保险库处于锁定状态，请先解锁".to_string());
        }
        Ok(guard
            .envelopes
            .values()
            .filter(|env| force_all || env.dirty != Some(false))
            .cloned()
            .collect())
    }

    pub async fn update_sync_meta(&self, patch: SyncMetaPatch) -> Result<VaultMeta, String> {
        let meta_path = self.active_meta_path().await;
        let (meta, maybe_reg) = {
            let mut guard = self.inner.write().await;
            if guard.meta.is_none() {
                let disk_meta = read_json_file::<VaultMeta>(&meta_path)
                    .await?
                    .ok_or_else(|| "本地保险库尚未初始化".to_string())?;
                guard.meta = Some(disk_meta);
            }
            let m = guard.meta.as_mut().unwrap();
            if let Some(v) = patch.enabled {
                m.sync.enabled = v;
            }
            if let Some(v) = patch.provider {
                m.sync.provider = Some(v);
            }
            if let Some(v) = patch.server_url {
                m.sync.server_url = v;
            }
            if let Some(v) = patch.username {
                m.sync.username = v;
            }
            if let Some(v) = patch.webdav_remote_dir {
                m.sync.webdav_remote_dir = Some(v);
            }
            if let Some(v) = patch.webdav_last_etag {
                m.sync.webdav_last_etag = v;
            }
            if let Some(v) = patch.gist_id {
                m.sync.gist_id = v;
            }
            if let Some(v) = patch.proxy_url {
                m.sync.proxy_url = v;
            }
            if let Some(v) = patch.last_server_seq {
                m.sync.last_server_seq = v;
            }
            if let Some(v) = patch.last_synced_at {
                m.sync.last_synced_at = v;
            }
            if let Some(v) = patch.auto_sync_on_unlock {
                m.sync.auto_sync_on_unlock = Some(v);
            }
            if let Some(v) = patch.auto_push_on_change {
                m.sync.auto_push_on_change = Some(v);
            }
            let cloned_meta = m.clone();

            let mut reg_to_persist = None;
            if let Some(ref mut reg) = guard.registry {
                if let Some(ref aid) = reg.active_account_id {
                    if let Some(entry) = reg.accounts.iter_mut().find(|a| &a.id == aid) {
                        entry.apply_sync_meta(&cloned_meta.sync);
                        reg_to_persist = Some(reg.clone());
                    }
                }
            }
            (cloned_meta, reg_to_persist)
        };

        atomic_write_json(&meta_path, &meta).await?;
        if let Some(reg) = maybe_reg {
            let _ = atomic_write_json(&self.registry_path(), &reg).await;
        }
        Ok(meta)
    }

    pub async fn initialize_from_remote(&self, params: RemoteInitParams) -> Result<String, String> {
        self.ensure_registry_loaded().await;

        let resolved_name = {
            let guard = self.inner.read().await;
            let accounts = guard
                .registry
                .as_ref()
                .map(|r| r.accounts.as_slice())
                .unwrap_or(&[]);
            let fallback = if params.username.trim().is_empty() {
                "云端同步账户"
            } else {
                params.username.trim()
            };
            Self::validate_or_resolve_name(
                accounts,
                params.account_name.as_deref(),
                fallback,
                None,
            )?
        };

        let mut derived_key =
            derive_master_key(params.master_password, params.kdf.clone()).await?;
        if !verify_key_check(&derived_key, &params.key_check) {
            derived_key.zeroize();
            return Err("主密码与云端保险库不匹配，无法解密数据".to_string());
        }

        self.lock().await;

        let account_id = Uuid::new_v4().to_string();
        let rel_dir = format!("accounts/{account_id}");
        let target_dir = self.account_dir_for_rel(&rel_dir);

        tokio::fs::create_dir_all(&target_dir)
            .await
            .map_err(|e| format!("创建账户保险库目录失败: {e}"))?;

        let now = now_ms();
        let meta = VaultMeta {
            schema_version: SCHEMA_VERSION,
            device_id: Uuid::new_v4().to_string(),
            created_at: now,
            kdf: params.kdf,
            key_check: params.key_check,
            sync: SyncConfigMeta {
                enabled: true,
                provider: Some(params.provider.clone()),
                server_url: params.server_url.clone(),
                username: params.username.clone(),
                webdav_remote_dir: params.webdav_remote_dir.clone(),
                webdav_last_etag: None,
                gist_id: params.gist_id.clone(),
                proxy_url: params.proxy_url.clone(),
                last_server_seq: 0,
                last_synced_at: None,
                auto_sync_on_unlock: Some(true),
                auto_push_on_change: Some(true),
                targets: vec![SyncTargetMeta {
                    id: params.target_id,
                    name: params.target_name,
                    enabled: true,
                    provider: params.provider,
                    server_url: params.server_url,
                    username: params.username,
                    webdav_remote_dir: params.webdav_remote_dir,
                    last_etag: None,
                    gist_id: params.gist_id,
                    proxy_url: params.proxy_url,
                    last_server_seq: 0,
                    last_synced_digest: None,
                    last_synced_at: None,
                }],
            },
        };

        let empty_envelopes = HashMap::new();
        atomic_write_json(&target_dir.join("vault.meta.json"), &meta).await?;
        atomic_write_json(
            &target_dir.join("vault.items.enc.json"),
            &VaultItemsDisk {
                schema_version: SCHEMA_VERSION,
                envelopes: empty_envelopes.clone(),
            },
        )
        .await?;

        let next_reg = {
            let mut guard = self.inner.write().await;
            let reg = guard.registry.get_or_insert_with(Default::default);
            let mut entry = VaultAccountEntryDisk {
                id: account_id.clone(),
                name: resolved_name,
                rel_dir,
                created_at: now,
                last_used_at: now,
                sync_enabled: true,
                sync_provider: None,
                sync_username: None,
                sync_target: None,
                sync_target_count: None,
            };
            entry.apply_sync_meta(&meta.sync);
            reg.accounts.push(entry);
            reg.active_account_id = Some(account_id.clone());
            let reg_snapshot = reg.clone();

            guard.master_key = Some(derived_key);
            guard.meta = Some(meta);
            guard.envelopes = empty_envelopes;
            guard.groups.clear();
            guard.hosts.clear();
            guard.snippets.clear();
            guard.preferences = Some(UserPreferences::default_with_time(now, 0));
            reg_snapshot
        };

        atomic_write_json(&self.registry_path(), &next_reg).await?;
        Ok(account_id)
    }

    pub async fn adopt_remote_kdf(
        &self,
        remote_master_password: String,
        remote_kdf: KdfParams,
        remote_key_check: CipherPayload,
    ) -> Result<(), String> {
        let meta_path = self.active_meta_path().await;
        let mut new_key = derive_master_key(remote_master_password, remote_kdf.clone()).await?;
        if !verify_key_check(&new_key, &remote_key_check) {
            new_key.zeroize();
            return Err("输入的云端主密码不正确，无法解密并合并云端保险库".to_string());
        }

        let (next_meta, next_envelopes) = {
            let mut guard = self.inner.write().await;
            if guard.master_key.is_none() {
                new_key.zeroize();
                return Err("保险库处于锁定状态，请先解锁".to_string());
            }
            if guard.meta.is_none() {
                new_key.zeroize();
                return Err("未找到本地保险库元数据".to_string());
            }

            let mut next_envelopes = HashMap::new();
            let untouched_group_ids: Vec<String> = guard
                .groups
                .values()
                .filter(|g| {
                    g.name == "默认服务器"
                        && g.sync_version == 1
                        && g.deleted_at.is_none()
                        && !guard
                            .hosts
                            .values()
                            .any(|h| h.group_id.as_deref() == Some(g.id.as_str()))
                })
                .map(|g| g.id.clone())
                .collect();

            for gid in untouched_group_ids {
                guard.groups.remove(&gid);
            }

            for group in guard.groups.values() {
                let env = encrypt_vault_item(
                    &new_key,
                    "group",
                    &group.id,
                    group,
                    EnvelopeMetaInput {
                        is_deleted: group.deleted_at.is_some(),
                        client_updated_at: group.updated_at,
                        dirty: Some(true),
                        server_seq: None,
                    },
                )?;
                next_envelopes.insert(group.id.clone(), env);
            }

            for host in guard.hosts.values() {
                let env = encrypt_vault_item(
                    &new_key,
                    "host",
                    &host.id,
                    host,
                    EnvelopeMetaInput {
                        is_deleted: host.deleted_at.is_some(),
                        client_updated_at: host.updated_at,
                        dirty: Some(true),
                        server_seq: None,
                    },
                )?;
                next_envelopes.insert(host.id.clone(), env);
            }

            for snippet in guard.snippets.values() {
                let env = encrypt_vault_item(
                    &new_key,
                    "snippet",
                    &snippet.id,
                    snippet,
                    EnvelopeMetaInput {
                        is_deleted: snippet.deleted_at.is_some(),
                        client_updated_at: snippet.updated_at,
                        dirty: Some(true),
                        server_seq: None,
                    },
                )?;
                next_envelopes.insert(snippet.id.clone(), env);
            }

            if let Some(prefs) = &guard.preferences {
                if prefs.sync_version > 1 {
                    let env = encrypt_vault_item(
                        &new_key,
                        "preferences",
                        &prefs.id,
                        prefs,
                        EnvelopeMetaInput {
                            is_deleted: false,
                            client_updated_at: prefs.updated_at,
                            dirty: Some(true),
                            server_seq: None,
                        },
                    )?;
                    next_envelopes.insert(prefs.id.clone(), env);
                }
            }

            if let Some(mut old_key) = guard.master_key.take() {
                old_key.zeroize();
            }
            guard.master_key = Some(new_key);
            guard.envelopes = next_envelopes.clone();

            let m = guard.meta.as_mut().unwrap();
            m.kdf = remote_kdf;
            m.key_check = remote_key_check;
            (m.clone(), next_envelopes)
        };

        atomic_write_json(&meta_path, &next_meta).await?;
        self.persist_envelopes(&next_envelopes).await?;
        Ok(())
    }

    fn store_decoded_envelope(guard: &mut VaultInner, key: &[u8; 32], remote: &EncryptedEnvelope) -> Result<(), String> {
        match remote.item_type.as_str() {
            "group" => {
                let g: HostGroup = decrypt_vault_item(key, remote)?;
                guard.groups.insert(g.id.clone(), g);
            }
            "host" => {
                let h: HostConfig = decrypt_vault_item(key, remote)?;
                guard.hosts.insert(h.id.clone(), h);
            }
            "snippet" => {
                let s: Snippet = decrypt_vault_item(key, remote)?;
                guard.snippets.insert(s.id.clone(), s);
            }
            "preferences" => {
                let p: UserPreferences = decrypt_vault_item(key, remote)?;
                guard.preferences = Some(p);
            }
            _ => {}
        }
        Ok(())
    }

    fn save_conflict_copy_if_needed(guard: &mut VaultInner, key: &[u8; 32], local_env: &EncryptedEnvelope) {
        if local_env.is_deleted {
            return;
        }
        let now = now_ms();
        let stamp = Local::now().format("%m-%d %H:%M").to_string();

        if local_env.item_type == "host" {
            if let Some(local_host) = guard.hosts.get(&local_env.item_id).cloned() {
                if local_host.deleted_at.is_none() {
                    let copy = HostConfig {
                        id: Uuid::new_v4().to_string(),
                        name: format!("{} (冲突副本 {})", local_host.name, stamp),
                        created_at: now,
                        updated_at: now,
                        sync_version: 1,
                        ..local_host
                    };
                    if let Ok(env) = encrypt_vault_item(
                        key,
                        "host",
                        &copy.id,
                        &copy,
                        EnvelopeMetaInput {
                            is_deleted: false,
                            client_updated_at: now,
                            dirty: Some(true),
                            server_seq: None,
                        },
                    ) {
                        guard.hosts.insert(copy.id.clone(), copy.clone());
                        guard.envelopes.insert(copy.id, env);
                    }
                }
            }
        } else if local_env.item_type == "snippet" {
            if let Some(local_snippet) = guard.snippets.get(&local_env.item_id).cloned() {
                if local_snippet.deleted_at.is_none() {
                    let copy = Snippet {
                        id: Uuid::new_v4().to_string(),
                        title: format!("{} (冲突副本 {})", local_snippet.title, stamp),
                        created_at: now,
                        updated_at: now,
                        sync_version: 1,
                        ..local_snippet
                    };
                    if let Ok(env) = encrypt_vault_item(
                        key,
                        "snippet",
                        &copy.id,
                        &copy,
                        EnvelopeMetaInput {
                            is_deleted: false,
                            client_updated_at: now,
                            dirty: Some(true),
                            server_seq: None,
                        },
                    ) {
                        guard.snippets.insert(copy.id.clone(), copy.clone());
                        guard.envelopes.insert(copy.id, env);
                    }
                }
            }
        }
    }

    pub async fn merge_snapshot_envelopes(
        &self,
        remote_items: &HashMap<String, EncryptedEnvelope>,
    ) -> Result<SnapshotMergeOutcome, String> {
        let (pulled_count, conflict_count, needs_push, maybe_persist) = {
            let mut guard = self.inner.write().await;
            let key = guard
                .master_key
                .ok_or_else(|| "保险库处于锁定状态，请先解锁".to_string())?;

            let mut pulled_count = 0usize;
            let mut conflict_count = 0usize;
            let mut changed = false;

            for (item_id, remote) in remote_items {
                let local_opt = guard.envelopes.get(item_id).cloned();
                let Some(mut local_env) = local_opt else {
                    Self::store_decoded_envelope(&mut guard, &key, remote)?;
                    let mut clean = remote.clone();
                    clean.dirty = Some(false);
                    guard.envelopes.insert(item_id.clone(), clean);
                    pulled_count += 1;
                    changed = true;
                    continue;
                };

                if local_env.ciphertext == remote.ciphertext {
                    if local_env.dirty != Some(false) {
                        local_env.dirty = Some(false);
                        guard.envelopes.insert(item_id.clone(), local_env);
                        changed = true;
                    }
                    continue;
                }

                if local_env.dirty != Some(true) {
                    if remote.client_updated_at >= local_env.client_updated_at {
                        Self::store_decoded_envelope(&mut guard, &key, remote)?;
                        let mut clean = remote.clone();
                        clean.dirty = Some(false);
                        guard.envelopes.insert(item_id.clone(), clean);
                        pulled_count += 1;
                        changed = true;
                    }
                    continue;
                }

                // Both local dirty and remote modified
                if remote.client_updated_at > local_env.client_updated_at {
                    conflict_count += 1;
                    Self::save_conflict_copy_if_needed(&mut guard, &key, &local_env);
                    Self::store_decoded_envelope(&mut guard, &key, remote)?;
                    let mut clean = remote.clone();
                    clean.dirty = Some(false);
                    guard.envelopes.insert(item_id.clone(), clean);
                    pulled_count += 1;
                    changed = true;
                } else {
                    conflict_count += 1;
                }
            }

            let needs_push = guard.envelopes.iter().any(|(id, env)| {
                if env.dirty != Some(false) {
                    return true;
                }
                match remote_items.get(id) {
                    None => true,
                    Some(r) => r.ciphertext != env.ciphertext,
                }
            });

            let persist = if changed {
                Some(guard.envelopes.clone())
            } else {
                None
            };
            (pulled_count, conflict_count, needs_push, persist)
        };

        if let Some(envelopes) = maybe_persist {
            self.persist_envelopes(&envelopes).await?;
        }

        Ok(SnapshotMergeOutcome {
            pulled_count,
            conflict_count,
            needs_push,
        })
    }

    pub async fn build_snapshot_map_for_upload(
        &self,
        next_revision: i64,
    ) -> Result<SnapshotUploadPayload, String> {
        let guard = self.inner.read().await;
        if guard.master_key.is_none() {
            return Err("保险库处于锁定状态，请先解锁".to_string());
        }

        let mut items = HashMap::new();
        let mut pushed_count = 0usize;

        for (id, env) in &guard.envelopes {
            let is_dirty = env.dirty != Some(false);
            if is_dirty {
                pushed_count += 1;
            }
            let mut copy = env.clone();
            copy.dirty = Some(false);
            copy.server_seq = Some(if is_dirty {
                next_revision
            } else {
                env.server_seq.unwrap_or(next_revision)
            });
            items.insert(id.clone(), copy);
        }

        Ok(SnapshotUploadPayload {
            items,
            pushed_count,
        })
    }

    // --- Multi-Target Redundant Sync Helpers ---

    pub async fn compute_envelopes_digest(&self) -> Result<String, String> {
        use sha2::{Digest, Sha256};

        let guard = self.inner.read().await;
        if guard.master_key.is_none() {
            return Err("保险库处于锁定状态，请先解锁".to_string());
        }

        let mut keys: Vec<&String> = guard.envelopes.keys().collect();
        keys.sort();

        let mut hasher = Sha256::new();
        for key in keys {
            if let Some(env) = guard.envelopes.get(key) {
                hasher.update(key.as_bytes());
                hasher.update(b"|");
                hasher.update(if env.is_deleted { b"1" } else { b"0" });
                hasher.update(b"|");
                hasher.update(env.client_updated_at.to_le_bytes());
                hasher.update(b"|");
                hasher.update(env.ciphertext.as_bytes());
                hasher.update(b"\n");
            }
        }
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(digest.len() * 2);
        for b in digest {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        Ok(hex)
    }

    pub async fn upsert_sync_target(&self, target: SyncTargetMeta) -> Result<VaultMeta, String> {
        let meta_path = self.active_meta_path().await;
        let (meta, maybe_reg) = {
            let mut guard = self.inner.write().await;
            if guard.meta.is_none() {
                let disk_meta = read_json_file::<VaultMeta>(&meta_path)
                    .await?
                    .ok_or_else(|| "本地保险库尚未初始化".to_string())?;
                guard.meta = Some(disk_meta);
            }
            let m = guard.meta.as_mut().unwrap();
            if m.sync.targets.is_empty() {
                m.sync.targets = m.sync.effective_targets();
            }
            if let Some(existing) = m.sync.targets.iter_mut().find(|t| t.id == target.id) {
                *existing = target;
            } else {
                m.sync.targets.push(target);
            }
            m.sync.sync_summary_from_targets();
            let cloned_meta = m.clone();

            let mut reg_to_persist = None;
            if let Some(ref mut reg) = guard.registry {
                if let Some(ref aid) = reg.active_account_id {
                    if let Some(entry) = reg.accounts.iter_mut().find(|a| &a.id == aid) {
                        entry.apply_sync_meta(&cloned_meta.sync);
                        reg_to_persist = Some(reg.clone());
                    }
                }
            }
            (cloned_meta, reg_to_persist)
        };

        atomic_write_json(&meta_path, &meta).await?;
        if let Some(reg) = maybe_reg {
            let _ = atomic_write_json(&self.registry_path(), &reg).await;
        }
        Ok(meta)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_sync_target_cursor(
        &self,
        target_id: &str,
        last_server_seq: i64,
        last_etag: Option<String>,
        last_synced_digest: Option<String>,
        synced_at: i64,
        gist_id_patch: Option<String>,
        server_url_patch: Option<String>,
    ) -> Result<(), String> {
        let meta_path = self.active_meta_path().await;
        let identity_changed = gist_id_patch.is_some() || server_url_patch.is_some();

        let (meta, maybe_reg) = {
            let mut guard = self.inner.write().await;
            if guard.meta.is_none() {
                let disk_meta = read_json_file::<VaultMeta>(&meta_path)
                    .await?
                    .ok_or_else(|| "本地保险库尚未初始化".to_string())?;
                guard.meta = Some(disk_meta);
            }
            let m = guard.meta.as_mut().unwrap();
            if m.sync.targets.is_empty() {
                m.sync.targets = m.sync.effective_targets();
            }
            if let Some(target) = m.sync.targets.iter_mut().find(|t| t.id == target_id) {
                target.last_server_seq = last_server_seq;
                target.last_etag = last_etag;
                target.last_synced_digest = last_synced_digest;
                target.last_synced_at = Some(synced_at);
                if let Some(gid) = gist_id_patch {
                    target.gist_id = Some(gid);
                    target.name =
                        default_target_name(&target.provider, &target.server_url, &target.username);
                }
                if let Some(url) = server_url_patch {
                    target.server_url = url;
                }
            }
            m.sync.sync_summary_from_targets();
            let cloned_meta = m.clone();

            let mut reg_to_persist = None;
            if identity_changed {
                if let Some(ref mut reg) = guard.registry {
                    if let Some(ref aid) = reg.active_account_id {
                        if let Some(entry) = reg.accounts.iter_mut().find(|a| &a.id == aid) {
                            entry.apply_sync_meta(&cloned_meta.sync);
                            reg_to_persist = Some(reg.clone());
                        }
                    }
                }
            }
            (cloned_meta, reg_to_persist)
        };

        atomic_write_json(&meta_path, &meta).await?;
        if let Some(reg) = maybe_reg {
            let _ = atomic_write_json(&self.registry_path(), &reg).await;
        }
        Ok(())
    }

    pub async fn set_sync_target_enabled(
        &self,
        target_id: &str,
        enabled: bool,
    ) -> Result<VaultMeta, String> {
        let meta_path = self.active_meta_path().await;
        let (meta, maybe_reg) = {
            let mut guard = self.inner.write().await;
            if guard.meta.is_none() {
                let disk_meta = read_json_file::<VaultMeta>(&meta_path)
                    .await?
                    .ok_or_else(|| "本地保险库尚未初始化".to_string())?;
                guard.meta = Some(disk_meta);
            }
            let m = guard.meta.as_mut().unwrap();
            if m.sync.targets.is_empty() {
                m.sync.targets = m.sync.effective_targets();
            }
            let Some(target) = m.sync.targets.iter_mut().find(|t| t.id == target_id) else {
                return Err("未找到指定的同步节点".to_string());
            };
            target.enabled = enabled;
            m.sync.sync_summary_from_targets();
            let cloned_meta = m.clone();

            let mut reg_to_persist = None;
            if let Some(ref mut reg) = guard.registry {
                if let Some(ref aid) = reg.active_account_id {
                    if let Some(entry) = reg.accounts.iter_mut().find(|a| &a.id == aid) {
                        entry.apply_sync_meta(&cloned_meta.sync);
                        reg_to_persist = Some(reg.clone());
                    }
                }
            }
            (cloned_meta, reg_to_persist)
        };

        atomic_write_json(&meta_path, &meta).await?;
        if let Some(reg) = maybe_reg {
            let _ = atomic_write_json(&self.registry_path(), &reg).await;
        }
        Ok(meta)
    }

    pub async fn remove_sync_target(&self, target_id: &str) -> Result<VaultMeta, String> {
        let meta_path = self.active_meta_path().await;
        let (meta, maybe_reg) = {
            let mut guard = self.inner.write().await;
            if guard.meta.is_none() {
                let disk_meta = read_json_file::<VaultMeta>(&meta_path)
                    .await?
                    .ok_or_else(|| "本地保险库尚未初始化".to_string())?;
                guard.meta = Some(disk_meta);
            }
            let m = guard.meta.as_mut().unwrap();
            if m.sync.targets.is_empty() {
                m.sync.targets = m.sync.effective_targets();
            }
            m.sync.targets.retain(|t| t.id != target_id);
            m.sync.sync_summary_from_targets();
            let cloned_meta = m.clone();

            let mut reg_to_persist = None;
            if let Some(ref mut reg) = guard.registry {
                if let Some(ref aid) = reg.active_account_id {
                    if let Some(entry) = reg.accounts.iter_mut().find(|a| &a.id == aid) {
                        entry.apply_sync_meta(&cloned_meta.sync);
                        reg_to_persist = Some(reg.clone());
                    }
                }
            }
            (cloned_meta, reg_to_persist)
        };

        atomic_write_json(&meta_path, &meta).await?;
        if let Some(reg) = maybe_reg {
            let _ = atomic_write_json(&self.registry_path(), &reg).await;
        }
        Ok(meta)
    }

    pub async fn clear_all_dirty_flags(&self, revision_hint: i64) -> Result<(), String> {
        let maybe_persist = {
            let mut guard = self.inner.write().await;
            if guard.master_key.is_none() {
                return Err("保险库处于锁定状态，请先解锁".to_string());
            }
            let mut changed = false;
            for env in guard.envelopes.values_mut() {
                if env.dirty != Some(false) {
                    env.dirty = Some(false);
                    if env.server_seq.is_none() {
                        env.server_seq = Some(revision_hint);
                    }
                    changed = true;
                }
            }
            if changed {
                Some(guard.envelopes.clone())
            } else {
                None
            }
        };

        if let Some(envelopes) = maybe_persist {
            self.persist_envelopes(&envelopes).await?;
        }
        Ok(())
    }

    pub async fn apply_remote_envelopes_only(
        &self,
        remote_envelopes: &[EncryptedEnvelope],
    ) -> Result<(usize, usize), String> {
        let (applied_count, conflict_count, maybe_persist) = {
            let mut guard = self.inner.write().await;
            let key = guard
                .master_key
                .ok_or_else(|| "保险库处于锁定状态，请先解锁".to_string())?;

            let mut applied_count = 0usize;
            let mut conflict_count = 0usize;
            let mut changed = false;

            for remote in remote_envelopes {
                if let Some(local_env) = guard.envelopes.get(&remote.item_id).cloned() {
                    if local_env.dirty == Some(true) {
                        if local_env.client_updated_at > remote.client_updated_at {
                            conflict_count += 1;
                            continue;
                        }
                        conflict_count += 1;
                        Self::save_conflict_copy_if_needed(&mut guard, &key, &local_env);
                    }
                }

                Self::store_decoded_envelope(&mut guard, &key, remote)?;
                let mut clean = remote.clone();
                clean.dirty = Some(false);
                guard.envelopes.insert(remote.item_id.clone(), clean);
                applied_count += 1;
                changed = true;
            }

            let persist = if changed {
                Some(guard.envelopes.clone())
            } else {
                None
            };
            (applied_count, conflict_count, persist)
        };

        if let Some(envelopes) = maybe_persist {
            self.persist_envelopes(&envelopes).await?;
        }
        Ok((applied_count, conflict_count))
    }

    pub async fn mark_envelopes_accepted_only(
        &self,
        accepted: &[SyncPushAcceptedItem],
    ) -> Result<(), String> {
        let maybe_persist = {
            let mut guard = self.inner.write().await;
            if guard.master_key.is_none() {
                return Err("保险库处于锁定状态，请先解锁".to_string());
            }
            let mut changed = false;
            for item in accepted {
                if let Some(env) = guard.envelopes.get_mut(&item.item_id) {
                    env.dirty = Some(false);
                    env.server_seq = Some(item.server_seq);
                    changed = true;
                }
            }
            if changed {
                Some(guard.envelopes.clone())
            } else {
                None
            }
        };

        if let Some(envelopes) = maybe_persist {
            self.persist_envelopes(&envelopes).await?;
        }
        Ok(())
    }

    pub async fn import_and_reencrypt_foreign_bundle(
        &self,
        remote_master_password: String,
        remote_bundle: &WebDavVaultBundle,
    ) -> Result<usize, String> {
        let mut foreign_key =
            derive_master_key(remote_master_password, remote_bundle.kdf.clone()).await?;
        if !verify_key_check(&foreign_key, &remote_bundle.key_check) {
            foreign_key.zeroize();
            return Err("输入的云端主密码不正确，无法解密并合并该冗余节点备份".to_string());
        }

        let import_res = {
            let mut guard = self.inner.write().await;
            let Some(local_key) = guard.master_key else {
                foreign_key.zeroize();
                return Err("保险库处于锁定状态，请先解锁".to_string());
            };

            let mut imported_count = 0usize;
            for (item_id, remote) in &remote_bundle.items {
                if let Some(local_env) = guard.envelopes.get(item_id) {
                    if local_env.client_updated_at >= remote.client_updated_at {
                        continue;
                    }
                }

                let meta_in = EnvelopeMetaInput {
                    is_deleted: remote.is_deleted,
                    client_updated_at: remote.client_updated_at,
                    dirty: Some(true),
                    server_seq: None,
                };

                match remote.item_type.as_str() {
                    "group" => {
                        let g: HostGroup = decrypt_vault_item(&foreign_key, remote)?;
                        let env = encrypt_vault_item(&local_key, "group", &g.id, &g, meta_in)?;
                        guard.groups.insert(g.id.clone(), g);
                        guard.envelopes.insert(item_id.clone(), env);
                        imported_count += 1;
                    }
                    "host" => {
                        let h: HostConfig = decrypt_vault_item(&foreign_key, remote)?;
                        let env = encrypt_vault_item(&local_key, "host", &h.id, &h, meta_in)?;
                        guard.hosts.insert(h.id.clone(), h);
                        guard.envelopes.insert(item_id.clone(), env);
                        imported_count += 1;
                    }
                    "snippet" => {
                        let s: Snippet = decrypt_vault_item(&foreign_key, remote)?;
                        let env = encrypt_vault_item(&local_key, "snippet", &s.id, &s, meta_in)?;
                        guard.snippets.insert(s.id.clone(), s);
                        guard.envelopes.insert(item_id.clone(), env);
                        imported_count += 1;
                    }
                    "preferences" => {
                        let p: UserPreferences = decrypt_vault_item(&foreign_key, remote)?;
                        let env =
                            encrypt_vault_item(&local_key, "preferences", &p.id, &p, meta_in)?;
                        guard.preferences = Some(p);
                        guard.envelopes.insert(item_id.clone(), env);
                        imported_count += 1;
                    }
                    _ => {}
                }
            }

            let persist = if imported_count > 0 {
                Some(guard.envelopes.clone())
            } else {
                None
            };
            (imported_count, persist)
        };

        foreign_key.zeroize();
        let (imported_count, maybe_persist) = import_res;
        if let Some(envelopes) = maybe_persist {
            self.persist_envelopes(&envelopes).await?;
        }
        Ok(imported_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_host_input(name: &str, hostname: &str) -> HostInput {
        HostInput {
            id: None,
            group_id: None,
            name: name.to_string(),
            hostname: hostname.to_string(),
            port: 22,
            username: "root".to_string(),
            auth_type: "password".to_string(),
            password: Some("secret123".to_string()),
            private_key: None,
            passphrase: None,
            tags: vec!["prod".to_string()],
            notes: String::new(),
            keep_alive_interval: 30,
        }
    }

    #[tokio::test]
    async fn test_multi_account_create_logout_remote_restore_and_switch() {
        let tmp_root =
            std::env::temp_dir().join(format!("xiziterm_multi_acc_{}", Uuid::new_v4()));
        let vault = VaultService::new_with_root(tmp_root.clone());

        // 0. Initially uninitialized
        let st0 = vault.get_status().await;
        assert!(!st0.initialized);
        assert!(st0.accounts.is_empty());

        // 1. User creates local Account "A" and saves "Host-A"
        vault
            .initialize("password_for_A".to_string(), Some("A".to_string()))
            .await
            .unwrap();
        vault
            .save_host(sample_host_input("Host-A", "10.0.0.1"))
            .await
            .unwrap();
        let st_a = vault.get_status().await;
        let id_a = st_a.active_account_id.clone().unwrap();
        assert_eq!(st_a.active_account_name.as_deref(), Some("A"));

        // Duplicate name "a" (case-insensitive) should be rejected
        let dup_err = vault
            .initialize("another_pw".to_string(), Some("a".to_string()))
            .await;
        assert!(dup_err.is_err());

        // 2. User exits Account A (logout) -> active_account_id becomes None, A stays preserved
        let st_logged_out = vault.logout().await.unwrap();
        assert!(st_logged_out.initialized);
        assert!(!st_logged_out.unlocked);
        assert!(st_logged_out.active_account_id.is_none());
        assert_eq!(st_logged_out.accounts.len(), 1);

        // 3. User restores remote Account "B" from cloud with its own master password & encrypted host
        let mut remote_kdf = create_default_kdf_params();
        remote_kdf.iterations = 10_000;
        let remote_key = derive_master_key("password_for_B".to_string(), remote_kdf.clone())
            .await
            .unwrap();
        let remote_key_check = create_key_check(&remote_key).unwrap();
        let now = now_ms();
        let remote_host = HostConfig {
            id: Uuid::new_v4().to_string(),
            group_id: None,
            name: "Host-B-Cloud".to_string(),
            hostname: "192.168.88.10".to_string(),
            port: 22,
            username: "ubuntu".to_string(),
            auth_type: "password".to_string(),
            password: Some("cloud_pw".to_string()),
            private_key: None,
            passphrase: None,
            tags: vec![],
            notes: String::new(),
            keep_alive_interval: 30,
            created_at: now,
            updated_at: now,
            deleted_at: None,
            sync_version: 1,
        };
        let remote_host_env = encrypt_vault_item(
            &remote_key,
            "host",
            &remote_host.id,
            &remote_host,
            EnvelopeMetaInput {
                is_deleted: false,
                client_updated_at: now,
                dirty: Some(false),
                server_seq: Some(1),
            },
        )
        .unwrap();
        let mut remote_items = HashMap::new();
        remote_items.insert(remote_host.id.clone(), remote_host_env);

        let id_b = vault
            .initialize_from_remote(RemoteInitParams {
                account_name: Some("B".to_string()),
                master_password: "password_for_B".to_string(),
                kdf: remote_kdf,
                key_check: remote_key_check,
                provider: "webdav".to_string(),
                server_url: "https://dav.example.com/dav/".to_string(),
                username: "cloud_user_b".to_string(),
                webdav_remote_dir: Some("/XiZiTerm".to_string()),
                gist_id: None,
                proxy_url: None,
                target_id: "target-b-webdav".to_string(),
                target_name: "WebDAV (cloud_user_b)".to_string(),
            })
            .await
            .unwrap();
        vault.merge_snapshot_envelopes(&remote_items).await.unwrap();

        // Both A and B exist locally now!
        let st_both = vault.get_status().await;
        assert_eq!(st_both.accounts.len(), 2);
        assert_eq!(st_both.active_account_name.as_deref(), Some("B"));
        let data_b = vault.get_active_data().await.unwrap();
        assert_eq!(data_b.hosts.len(), 1);
        assert_eq!(data_b.hosts[0].name, "Host-B-Cloud");

        // 4. Switch back to Account A anytime -> sees ONLY Host-A
        let data_a = vault
            .unlock("password_for_A".to_string(), Some(id_a.clone()))
            .await
            .unwrap();
        assert_eq!(data_a.hosts.len(), 1);
        assert_eq!(data_a.hosts[0].name, "Host-A");

        // 5. Switch back to Account B anytime -> sees ONLY Host-B-Cloud
        let data_b_again = vault
            .unlock("password_for_B".to_string(), Some(id_b.clone()))
            .await
            .unwrap();
        assert_eq!(data_b_again.hosts.len(), 1);
        assert_eq!(data_b_again.hosts[0].name, "Host-B-Cloud");

        // 6. Rename Account A -> "个人本地A", and remove Account A
        let st_renamed = vault
            .rename_account(&id_a, "个人本地A".to_string())
            .await
            .unwrap();
        assert!(st_renamed.accounts.iter().any(|a| a.name == "个人本地A"));

        let st_after_del = vault.delete_account(&id_a).await.unwrap();
        assert_eq!(st_after_del.accounts.len(), 1);
        assert_eq!(st_after_del.accounts[0].name, "B");

        let _ = std::fs::remove_dir_all(&tmp_root);
    }

    #[tokio::test]
    async fn test_legacy_single_vault_auto_migrates_into_multi_account_registry() {
        let tmp_root =
            std::env::temp_dir().join(format!("xiziterm_legacy_mig_{}", Uuid::new_v4()));
        let legacy_dir = tmp_root.join("vault");
        tokio::fs::create_dir_all(&legacy_dir).await.unwrap();

        let mut kdf = create_default_kdf_params();
        kdf.iterations = 10_000;
        let key = derive_master_key("legacy_master_pw".to_string(), kdf.clone())
            .await
            .unwrap();
        let key_check = create_key_check(&key).unwrap();
        let now = now_ms();
        let meta = VaultMeta {
            schema_version: SCHEMA_VERSION,
            device_id: "dev-legacy".to_string(),
            created_at: now,
            kdf,
            key_check,
            sync: SyncConfigMeta {
                enabled: true,
                provider: Some("webdav".to_string()),
                server_url: "https://dav.jianguoyun.com/dav/".to_string(),
                username: "legacy_ops".to_string(),
                webdav_remote_dir: Some("/XiZiTerm".to_string()),
                webdav_last_etag: None,
                gist_id: None,
                proxy_url: None,
                last_server_seq: 3,
                last_synced_at: Some(now),
                auto_sync_on_unlock: Some(true),
                auto_push_on_change: Some(true),
                targets: Vec::new(),
            },
        };
        atomic_write_json(&legacy_dir.join("vault.meta.json"), &meta)
            .await
            .unwrap();
        atomic_write_json(
            &legacy_dir.join("vault.items.enc.json"),
            &VaultItemsDisk {
                schema_version: SCHEMA_VERSION,
                envelopes: HashMap::new(),
            },
        )
        .await
        .unwrap();

        let vault = VaultService::new_with_root(tmp_root.clone());
        let st = vault.get_status().await;
        assert!(st.initialized);
        assert_eq!(st.accounts.len(), 1);
        assert_eq!(st.accounts[0].name, "legacy_ops");
        assert!(st.accounts[0].sync_enabled);

        let unlocked = vault
            .unlock("legacy_master_pw".to_string(), None)
            .await
            .unwrap();
        assert_eq!(unlocked.preferences.id, "preferences");

        let _ = std::fs::remove_dir_all(&tmp_root);
    }
}
