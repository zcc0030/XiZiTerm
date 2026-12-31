use reqwest::{Client, Method};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;

use crate::models::{
    default_target_name, ServerHealthInfo, SyncAuthResponse, SyncBindCredentials,
    SyncBindTokenPayload, SyncGistBindPayload, SyncGistTestPayload, SyncGistTestResult,
    SyncLocalDirBindPayload, SyncLocalDirTestResult, SyncMeResponse, SyncNowOptions,
    SyncOptionsPatch, SyncPullResponse, SyncPushResponse, SyncRestorePayload, SyncRunResult,
    SyncStateChangedEvent, SyncStatusInfo, SyncTargetMeta, SyncTargetStatusInfo,
    SyncWebDavBindPayload, SyncWebDavTestPayload, SyncWebDavTestResult, VaultData,
    WebDavVaultBundle, IPC_EVENT_SYNC_STATE,
};
use crate::services::crypto::SCHEMA_VERSION;
use crate::services::gist::{
    extract_gist_id, fetch_gist_vault_bundle, test_gist_connection, upsert_gist_vault_bundle,
    GistConnectionConfig, GistGetResult, GistProviderKind,
};
use crate::services::local_sync::{
    compute_local_dir_disk_fingerprint, infer_cloud_drive_label, read_local_dir_vault_bundle,
    test_local_sync_dir, write_local_dir_vault_bundle, LocalDirGetResult,
};
use crate::services::secret_store::{
    clear_sync_secret, load_sync_secrets_map, save_sync_secrets_map, StoredSyncSecret,
};
use crate::services::vault::{now_ms, RemoteInitParams, SyncMetaPatch, VaultService};
use crate::services::webdav::{
    get_webdav_vault_bundle, normalize_webdav_target, put_webdav_vault_bundle,
    test_webdav_connection, WebDavConnectionConfig, WebDavGetResult, WebDavPutError,
};

pub const REMOTE_MASTER_PASSWORD_REQUIRED_PREFIX: &str = "NEED_REMOTE_MASTER_PASSWORD:";

fn normalize_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("服务器地址必须以 http:// 或 https:// 开头".to_string());
    }
    Ok(trimmed.to_string())
}

#[derive(Deserialize)]
struct ErrorReply {
    error: Option<String>,
}

#[derive(Deserialize)]
struct HealthReply {
    status: Option<String>,
    version: Option<String>,
    timestamp: Option<i64>,
}

async fn http_json<T: DeserializeOwned>(
    client: &Client,
    method: Method,
    url: &str,
    token: Option<&str>,
    body: Option<serde_json::Value>,
    timeout_ms: u64,
) -> Result<T, String> {
    let mut req = client
        .request(method, url)
        .timeout(Duration::from_millis(timeout_ms))
        .header("Accept", "application/json");

    if let Some(tok) = token {
        req = req.header("Authorization", format!("Bearer {tok}"));
    }
    if let Some(b) = body {
        req = req.json(&b);
    }

    let res = req.send().await.map_err(|e| {
        if e.is_timeout() {
            "连接云同步服务器超时，请检查地址与网络".to_string()
        } else {
            format!("请求云同步服务器失败: {e}")
        }
    })?;

    let status = res.status();
    let text = res.text().await.unwrap_or_default();

    if !status.is_success() {
        if let Ok(err_obj) = serde_json::from_str::<ErrorReply>(&text) {
            if let Some(msg) = err_obj.error.filter(|s| !s.trim().is_empty()) {
                return Err(msg);
            }
        }
        return Err(format!("服务器返回错误 HTTP {}", status.as_u16()));
    }

    serde_json::from_str::<T>(&text).map_err(|e| format!("解析服务器响应 JSON 失败: {e}"))
}

#[derive(Debug, Clone, Default)]
struct TargetRuntimeStatus {
    state: String,
    last_error: Option<String>,
}

struct SyncRuntimeInner {
    state: String,
    last_error: Option<String>,
    target_states: HashMap<String, TargetRuntimeStatus>,
    cached_secrets: Option<HashMap<String, StoredSyncSecret>>,
    state_seq: u64,
}

#[derive(Clone)]
pub struct SyncService {
    http: Client,
    runtime: Arc<RwLock<SyncRuntimeInner>>,
    sync_lock: Arc<Mutex<()>>,
    debounce_gen: Arc<AtomicU64>,
}

fn secret_present(provider: &str, server_url: &str, secret: Option<&StoredSyncSecret>) -> bool {
    match provider {
        "self-hosted" => {
            matches!(secret, Some(StoredSyncSecret::SelfHosted { ref token }) if !token.is_empty())
        }
        "webdav" => {
            matches!(secret, Some(StoredSyncSecret::Webdav { ref password }) if !password.is_empty())
        }
        "gitee-gist" => {
            matches!(secret, Some(StoredSyncSecret::GiteeGist { ref token }) if !token.is_empty())
        }
        "github-gist" => {
            matches!(secret, Some(StoredSyncSecret::GithubGist { ref token }) if !token.is_empty())
        }
        "local-dir" => !server_url.trim().is_empty(),
        _ => false,
    }
}

fn resolve_bind_target_id(
    existing_targets: &[SyncTargetMeta],
    provider: &str,
    server_url: &str,
    username: &str,
    webdav_remote_dir: Option<&str>,
    gist_id: Option<&str>,
) -> (String, bool) {
    let matched = existing_targets.iter().find(|t| {
        if t.provider != provider {
            return false;
        }
        match provider {
            "local-dir" => t.server_url.trim().eq_ignore_ascii_case(server_url.trim()),
            "webdav" => {
                t.server_url
                    .trim()
                    .trim_end_matches('/')
                    .eq_ignore_ascii_case(server_url.trim().trim_end_matches('/'))
                    && t.webdav_remote_dir.as_deref().unwrap_or("/XiZiTerm")
                        == webdav_remote_dir.unwrap_or("/XiZiTerm")
                    && t.username.eq_ignore_ascii_case(username.trim())
            }
            "gitee-gist" | "github-gist" => {
                if gist_id.is_some() && t.gist_id.as_deref() == gist_id {
                    true
                } else {
                    gist_id.is_none()
                        && t.gist_id.is_none()
                        && t.username.eq_ignore_ascii_case(username.trim())
                }
            }
            "self-hosted" => {
                t.server_url
                    .trim()
                    .trim_end_matches('/')
                    .eq_ignore_ascii_case(server_url.trim().trim_end_matches('/'))
                    && t.username.eq_ignore_ascii_case(username.trim())
            }
            _ => false,
        }
    });

    if let Some(m) = matched {
        let has_others = existing_targets.iter().any(|t| t.id != m.id);
        (m.id.clone(), has_others)
    } else {
        (Uuid::new_v4().to_string(), !existing_targets.is_empty())
    }
}

impl SyncService {
    pub fn new() -> Self {
        let http = Client::builder()
            .user_agent(concat!("XiZiTerm/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(6))
            .pool_idle_timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default();

        Self {
            http,
            runtime: Arc::new(RwLock::new(SyncRuntimeInner {
                state: "idle".to_string(),
                last_error: None,
                target_states: HashMap::new(),
                cached_secrets: None,
                state_seq: 1,
            })),
            sync_lock: Arc::new(Mutex::new(())),
            debounce_gen: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn spawn_auto_push_watcher(&self, app: AppHandle, vault: VaultService) {
        let sync_clone = self.clone();
        let notify = vault.mutation_notifier();

        tauri::async_runtime::spawn(async move {
            loop {
                notify.notified().await;
                let meta = vault.get_meta().await;
                let should_push = vault.is_unlocked().await
                    && meta.as_ref().is_some_and(|m| {
                        m.sync.enabled && m.sync.auto_push_on_change.unwrap_or(true)
                    });
                if !should_push {
                    continue;
                }

                let my_gen = sync_clone.debounce_gen.fetch_add(1, Ordering::SeqCst) + 1;
                let sync_inner = sync_clone.clone();
                let app_inner = app.clone();
                let vault_inner = vault.clone();

                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                    if sync_inner.debounce_gen.load(Ordering::SeqCst) == my_gen {
                        let _ = sync_inner.sync_now(&app_inner, &vault_inner, None).await;
                    }
                });
            }
        });
    }

    pub fn spawn_local_dir_watcher(&self, app: AppHandle, vault: VaultService) {
        let sync_clone = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(4)).await;
                if !vault.is_unlocked().await {
                    continue;
                }
                let Some(meta) = vault.get_meta().await else {
                    continue;
                };
                if !meta.sync.auto_sync_on_unlock.unwrap_or(true) {
                    continue;
                }
                let mut changed = false;
                for target in meta.sync.effective_targets() {
                    if !target.enabled
                        || target.provider != "local-dir"
                        || target.server_url.trim().is_empty()
                    {
                        continue;
                    }
                    let disk_fp =
                        compute_local_dir_disk_fingerprint(std::path::Path::new(&target.server_url));
                    if let Some(fp) = disk_fp {
                        if target.last_etag.as_deref() != Some(fp.as_str()) {
                            changed = true;
                            break;
                        }
                    }
                }
                if changed {
                    let _ = sync_clone.sync_now(&app, &vault, None).await;
                }
            }
        });
    }

    async fn load_secrets_map(&self, vault: &VaultService) -> HashMap<String, StoredSyncSecret> {
        {
            let guard = self.runtime.read().await;
            if let Some(ref map) = guard.cached_secrets {
                return map.clone();
            }
        }
        let active_dir = vault.active_vault_dir().await;
        let loaded = load_sync_secrets_map(&active_dir).await;
        self.runtime.write().await.cached_secrets = Some(loaded.clone());
        loaded
    }

    async fn load_target_secret(
        &self,
        vault: &VaultService,
        target_id: &str,
    ) -> Option<StoredSyncSecret> {
        let map = self.load_secrets_map(vault).await;
        map.get(target_id).cloned()
    }

    async fn save_target_secret(
        &self,
        vault: &VaultService,
        target_id: &str,
        secret: StoredSyncSecret,
    ) -> Result<(), String> {
        let mut map = self.load_secrets_map(vault).await;
        map.insert(target_id.to_string(), secret);
        let active_dir = vault.active_vault_dir().await;
        save_sync_secrets_map(&active_dir, &map).await?;
        self.runtime.write().await.cached_secrets = Some(map);
        Ok(())
    }

    async fn remove_target_secret(
        &self,
        vault: &VaultService,
        target_id: &str,
    ) -> Result<(), String> {
        let mut map = self.load_secrets_map(vault).await;
        map.remove(target_id);
        let active_dir = vault.active_vault_dir().await;
        save_sync_secrets_map(&active_dir, &map).await?;
        self.runtime.write().await.cached_secrets = Some(map);
        Ok(())
    }

    async fn clear_all_secrets(&self, vault: &VaultService) {
        self.runtime.write().await.cached_secrets = Some(HashMap::new());
        let active_dir = vault.active_vault_dir().await;
        clear_sync_secret(&active_dir).await;
    }

    pub async fn get_token(&self, vault: &VaultService, target_id: Option<&str>) -> Option<String> {
        let map = self.load_secrets_map(vault).await;
        if let Some(tid) = target_id {
            return match map.get(tid) {
                Some(StoredSyncSecret::SelfHosted { token }) => Some(token.clone()),
                _ => None,
            };
        }
        map.values().find_map(|s| match s {
            StoredSyncSecret::SelfHosted { token } if !token.is_empty() => Some(token.clone()),
            _ => None,
        })
    }

    pub async fn get_status(&self, vault: &VaultService) -> SyncStatusInfo {
        let secrets_map = self.load_secrets_map(vault).await;

        let (meta, pending_count, state, last_error, target_states, state_seq) = loop {
            let (st, err, tstates, seq_before) = {
                let rt = self.runtime.read().await;
                (
                    rt.state.clone(),
                    rt.last_error.clone(),
                    rt.target_states.clone(),
                    rt.state_seq,
                )
            };
            let m = vault.get_meta().await;
            let pending = vault.get_pending_count().await;
            let seq_after = self.runtime.read().await.state_seq;
            if seq_before == seq_after {
                break (m, pending, st, err, tstates, seq_before);
            }
        };

        let effective_targets = meta
            .as_ref()
            .map(|m| m.sync.effective_targets())
            .unwrap_or_default();

        let targets: Vec<SyncTargetStatusInfo> = effective_targets
            .iter()
            .map(|t| {
                let has_tok = secret_present(&t.provider, &t.server_url, secrets_map.get(&t.id));
                let rt_t = target_states.get(&t.id);
                let t_state = rt_t
                    .map(|r| r.state.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        if !t.enabled {
                            "idle".to_string()
                        } else if t.last_synced_at.is_some() {
                            "synced".to_string()
                        } else {
                            "idle".to_string()
                        }
                    });
                let t_err = rt_t.and_then(|r| r.last_error.clone());
                SyncTargetStatusInfo {
                    id: t.id.clone(),
                    name: t.name.clone(),
                    enabled: t.enabled,
                    provider: t.provider.clone(),
                    server_url: t.server_url.clone(),
                    username: t.username.clone(),
                    webdav_remote_dir: t.webdav_remote_dir.clone(),
                    gist_id: t.gist_id.clone(),
                    proxy_url: t.proxy_url.clone(),
                    last_server_seq: t.last_server_seq,
                    last_synced_at: t.last_synced_at,
                    has_token: has_tok,
                    state: t_state,
                    last_error: t_err,
                }
            })
            .collect();

        let sync = meta.as_ref().map(|m| &m.sync);
        let provider = sync
            .and_then(|s| s.provider.clone())
            .unwrap_or_else(|| "self-hosted".to_string());
        let has_token = targets.iter().any(|t| t.enabled && t.has_token)
            || secret_present(
                &provider,
                sync.map(|s| s.server_url.as_str()).unwrap_or(""),
                secrets_map.get("legacy-primary"),
            );

        SyncStatusInfo {
            enabled: targets.iter().any(|t| t.enabled),
            provider,
            server_url: sync.map(|s| s.server_url.clone()).unwrap_or_default(),
            username: sync.map(|s| s.username.clone()).unwrap_or_default(),
            webdav_remote_dir: Some(
                sync.and_then(|s| s.webdav_remote_dir.clone())
                    .unwrap_or_else(|| "/XiZiTerm".to_string()),
            ),
            gist_id: sync.and_then(|s| s.gist_id.clone()),
            proxy_url: sync.and_then(|s| s.proxy_url.clone()),
            last_server_seq: sync.map(|s| s.last_server_seq).unwrap_or(0),
            last_synced_at: sync.and_then(|s| s.last_synced_at),
            auto_sync_on_unlock: sync.and_then(|s| s.auto_sync_on_unlock).unwrap_or(true),
            auto_push_on_change: sync.and_then(|s| s.auto_push_on_change).unwrap_or(true),
            pending_count,
            state,
            last_error,
            has_token,
            state_seq,
            targets,
        }
    }

    async fn emit_state(&self, app: &AppHandle, vault: &VaultService, vault_updated: bool) {
        let status = self.get_status(vault).await;
        let _ = app.emit(
            IPC_EVENT_SYNC_STATE,
            SyncStateChangedEvent {
                status,
                vault_updated,
            },
        );
    }

    pub async fn on_vault_unlocked(&self, app: &AppHandle, vault: &VaultService) {
        self.emit_state(app, vault, false).await;
        let meta = vault.get_meta().await;
        if meta
            .as_ref()
            .is_some_and(|m| m.sync.enabled && m.sync.auto_sync_on_unlock.unwrap_or(true))
        {
            let sync_clone = self.clone();
            let app_clone = app.clone();
            let vault_clone = vault.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(120)).await;
                let _ = sync_clone.sync_now(&app_clone, &vault_clone, None).await;
            });
        }
    }

    pub async fn on_vault_locked(&self) {
        self.debounce_gen.fetch_add(1, Ordering::SeqCst);
        let mut rt = self.runtime.write().await;
        rt.state = "idle".to_string();
        rt.last_error = None;
        rt.target_states.clear();
        rt.cached_secrets = None;
        rt.state_seq += 1;
    }

    pub async fn test_server(&self, server_url: &str) -> Result<ServerHealthInfo, String> {
        let base = normalize_server_url(server_url)?;
        let res: HealthReply = http_json(
            &self.http,
            Method::GET,
            &format!("{base}/api/health"),
            None,
            None,
            8_000,
        )
        .await?;

        if res.status.as_deref() != Some("ok") {
            return Err("目标地址不是有效的 XiZiTerm 云同步服务端".to_string());
        }
        Ok(ServerHealthInfo {
            version: res.version.unwrap_or_else(|| "0.1.0".to_string()),
            timestamp: res.timestamp.unwrap_or_else(now_ms),
        })
    }

    pub async fn register_and_bind(
        &self,
        app: &AppHandle,
        vault: &VaultService,
        payload: SyncBindCredentials,
    ) -> Result<SyncStatusInfo, String> {
        if !vault.is_unlocked().await {
            return Err("请先解锁本地保险库".to_string());
        }
        let meta = vault
            .get_meta()
            .await
            .ok_or_else(|| "未找到本地保险库元数据".to_string())?;
        let base = normalize_server_url(&payload.server_url)?;

        let auth: SyncAuthResponse = http_json(
            &self.http,
            Method::POST,
            &format!("{base}/api/auth/register"),
            None,
            Some(serde_json::json!({
                "username": payload.username.trim(),
                "password": payload.password,
                "deviceId": meta.device_id,
                "kdf": meta.kdf,
                "keyCheck": meta.key_check,
                "inviteCode": payload.invite_code.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            })),
            15_000,
        )
        .await?;

        let existing = meta.sync.effective_targets();
        let (target_id, _) =
            resolve_bind_target_id(&existing, "self-hosted", &base, &auth.username, None, None);

        self.save_target_secret(
            vault,
            &target_id,
            StoredSyncSecret::SelfHosted { token: auth.token },
        )
        .await?;

        let target = SyncTargetMeta {
            id: target_id,
            name: default_target_name("self-hosted", &base, &auth.username),
            enabled: true,
            provider: "self-hosted".to_string(),
            server_url: base,
            username: auth.username,
            webdav_remote_dir: None,
            last_etag: None,
            gist_id: None,
            proxy_url: None,
            last_server_seq: 0,
            last_synced_digest: None,
            last_synced_at: None,
        };
        vault.upsert_sync_target(target).await?;

        self.sync_now(
            app,
            vault,
            Some(SyncNowOptions {
                force_full: Some(true),
                target_id: None,
            }),
        )
        .await?;
        Ok(self.get_status(vault).await)
    }

    pub async fn login_and_bind(
        &self,
        app: &AppHandle,
        vault: &VaultService,
        payload: SyncBindCredentials,
    ) -> Result<SyncStatusInfo, String> {
        if !vault.is_unlocked().await {
            return Err("请先解锁本地保险库".to_string());
        }
        let meta = vault
            .get_meta()
            .await
            .ok_or_else(|| "未找到本地保险库元数据".to_string())?;
        let base = normalize_server_url(&payload.server_url)?;

        let auth: SyncAuthResponse = http_json(
            &self.http,
            Method::POST,
            &format!("{base}/api/auth/login"),
            None,
            Some(serde_json::json!({
                "username": payload.username.trim(),
                "password": payload.password,
                "deviceId": meta.device_id,
            })),
            15_000,
        )
        .await?;

        let existing = meta.sync.effective_targets();
        let (target_id, has_other_targets) =
            resolve_bind_target_id(&existing, "self-hosted", &base, &auth.username, None, None);

        let key_ok = vault.verify_master_key_against(&auth.key_check).await?;
        if auth.kdf.salt != meta.kdf.salt || !key_ok {
            if has_other_targets {
                return Err(
                    "该自建 VPS 账号使用了与当前账户现有同步节点不同的加密盐值；请在自建 VPS 上使用「首次注册」创建新同步用户名以加入多端冗余，或退出当前账户将其恢复为独立账户"
                        .to_string(),
                );
            }
            if let Some(mp) = payload.master_password.filter(|s| !s.is_empty()) {
                vault
                    .adopt_remote_kdf(mp, auth.kdf, auth.key_check)
                    .await?;
            } else {
                return Err(format!(
                    "{REMOTE_MASTER_PASSWORD_REQUIRED_PREFIX}检测到该云端账号已有加密保险库（加密盐值与本机不同），请在下方输入云端保险库的主密码以验证并自动合并数据"
                ));
            }
        }

        self.save_target_secret(
            vault,
            &target_id,
            StoredSyncSecret::SelfHosted { token: auth.token },
        )
        .await?;

        let target = SyncTargetMeta {
            id: target_id,
            name: default_target_name("self-hosted", &base, &auth.username),
            enabled: true,
            provider: "self-hosted".to_string(),
            server_url: base,
            username: auth.username,
            webdav_remote_dir: None,
            last_etag: None,
            gist_id: None,
            proxy_url: None,
            last_server_seq: 0,
            last_synced_digest: None,
            last_synced_at: None,
        };
        vault.upsert_sync_target(target).await?;

        self.sync_now(
            app,
            vault,
            Some(SyncNowOptions {
                force_full: Some(true),
                target_id: None,
            }),
        )
        .await?;
        Ok(self.get_status(vault).await)
    }

    pub async fn bind_with_token(
        &self,
        app: &AppHandle,
        vault: &VaultService,
        payload: SyncBindTokenPayload,
    ) -> Result<SyncStatusInfo, String> {
        if !vault.is_unlocked().await {
            return Err("请先解锁本地保险库".to_string());
        }
        let meta = vault
            .get_meta()
            .await
            .ok_or_else(|| "未找到本地保险库元数据".to_string())?;
        let base = normalize_server_url(&payload.server_url)?;
        let token = payload.token.trim().to_string();
        if token.is_empty() {
            return Err("请输入有效的认证 Token".to_string());
        }

        let me: SyncMeResponse = http_json(
            &self.http,
            Method::GET,
            &format!("{base}/api/auth/me"),
            Some(&token),
            None,
            15_000,
        )
        .await?;

        let existing = meta.sync.effective_targets();
        let (target_id, has_other_targets) =
            resolve_bind_target_id(&existing, "self-hosted", &base, &me.username, None, None);

        let key_ok = vault.verify_master_key_against(&me.key_check).await?;
        if me.kdf.salt != meta.kdf.salt || !key_ok {
            if has_other_targets {
                return Err(
                    "该 Token 对应的自建 VPS 账号使用了不同的加密盐值；请在 VPS 上新注册同步账号以加入多端冗余，或退出当前账户将其恢复为独立账户"
                        .to_string(),
                );
            }
            if let Some(mp) = payload.master_password.filter(|s| !s.is_empty()) {
                vault.adopt_remote_kdf(mp, me.kdf, me.key_check).await?;
            } else {
                return Err(format!(
                    "{REMOTE_MASTER_PASSWORD_REQUIRED_PREFIX}检测到该 Token 对应的云端已有加密保险库（盐值与本机不同），请在下方输入云端保险库的主密码以验证并合并"
                ));
            }
        }

        self.save_target_secret(vault, &target_id, StoredSyncSecret::SelfHosted { token })
            .await?;

        let target = SyncTargetMeta {
            id: target_id,
            name: default_target_name("self-hosted", &base, &me.username),
            enabled: true,
            provider: "self-hosted".to_string(),
            server_url: base,
            username: me.username,
            webdav_remote_dir: None,
            last_etag: None,
            gist_id: None,
            proxy_url: None,
            last_server_seq: 0,
            last_synced_digest: None,
            last_synced_at: None,
        };
        vault.upsert_sync_target(target).await?;

        self.sync_now(
            app,
            vault,
            Some(SyncNowOptions {
                force_full: Some(true),
                target_id: None,
            }),
        )
        .await?;
        Ok(self.get_status(vault).await)
    }

    pub async fn test_webdav(
        &self,
        payload: SyncWebDavTestPayload,
    ) -> Result<SyncWebDavTestResult, String> {
        test_webdav_connection(
            &self.http,
            &WebDavConnectionConfig {
                server_url: payload.server_url,
                username: payload.username,
                password: payload.password,
                remote_dir: payload.remote_dir,
            },
        )
        .await
    }

    pub async fn bind_webdav(
        &self,
        app: &AppHandle,
        vault: &VaultService,
        payload: SyncWebDavBindPayload,
    ) -> Result<SyncStatusInfo, String> {
        if !vault.is_unlocked().await {
            return Err("请先解锁本地保险库".to_string());
        }
        let meta = vault
            .get_meta()
            .await
            .ok_or_else(|| "未找到本地保险库元数据".to_string())?;

        let remote_dir = if payload.remote_dir.trim().is_empty() {
            "/XiZiTerm".to_string()
        } else {
            payload.remote_dir.trim().to_string()
        };

        let config = WebDavConnectionConfig {
            server_url: payload.server_url.trim().to_string(),
            username: payload.username.trim().to_string(),
            password: payload.password,
            remote_dir,
        };

        let target_norm = normalize_webdav_target(&config.server_url, &config.remote_dir)?;
        let check = test_webdav_connection(&self.http, &config).await?;
        if !check.writable {
            let hint = check
                .available_shares
                .as_ref()
                .filter(|s| !s.is_empty())
                .map(|shares| {
                    let list = shares
                        .iter()
                        .take(6)
                        .map(|s| format!("/{s}/XiZiTerm"))
                        .collect::<Vec<_>>()
                        .join("、");
                    format!("（检测到可用共享目录：{list}）")
                })
                .unwrap_or_default();
            return Err(format!("{}{}", check.message, hint));
        }

        let existing = meta.sync.effective_targets();
        let (target_id, has_other_targets) = resolve_bind_target_id(
            &existing,
            "webdav",
            &config.server_url,
            &config.username,
            Some(&target_norm.normalized_dir),
            None,
        );

        if let WebDavGetResult::Ok { bundle, .. } =
            get_webdav_vault_bundle(&self.http, &config, None).await?
        {
            let key_ok = vault.verify_master_key_against(&bundle.key_check).await?;
            if bundle.kdf.salt != meta.kdf.salt || !key_ok {
                if let Some(mp) = payload.master_password.filter(|s| !s.is_empty()) {
                    if has_other_targets {
                        vault
                            .import_and_reencrypt_foreign_bundle(mp, &bundle)
                            .await?;
                        let next_rev = bundle.revision.max(0) + 1;
                        let fresh_meta = vault
                            .get_meta()
                            .await
                            .ok_or_else(|| "未找到保险库元数据".to_string())?;
                        let snapshot = vault.build_snapshot_map_for_upload(next_rev).await?;
                        let unified = WebDavVaultBundle {
                            format: "xiziterm-e2ee-webdav-v1".to_string(),
                            schema_version: SCHEMA_VERSION,
                            updated_at: now_ms(),
                            updated_by_device_id: fresh_meta.device_id,
                            revision: next_rev,
                            kdf: fresh_meta.kdf,
                            key_check: fresh_meta.key_check,
                            items: snapshot.items,
                        };
                        put_webdav_vault_bundle(&self.http, &config, &unified, None, None)
                            .await
                            .map_err(|e| match e {
                                WebDavPutError::Conflict => "WebDAV 并发写入冲突".to_string(),
                                WebDavPutError::Other(m) => m,
                            })?;
                    } else {
                        vault
                            .adopt_remote_kdf(mp, bundle.kdf, bundle.key_check)
                            .await?;
                    }
                } else {
                    return Err(format!(
                        "{REMOTE_MASTER_PASSWORD_REQUIRED_PREFIX}检测到该 WebDAV 目录中已存在加密保险库，请在下方输入该云端保险库的主密码以验证并自动合并本地与云端数据"
                    ));
                }
            }
        }

        self.save_target_secret(
            vault,
            &target_id,
            StoredSyncSecret::Webdav {
                password: config.password.clone(),
            },
        )
        .await?;

        let target = SyncTargetMeta {
            id: target_id,
            name: default_target_name("webdav", &config.server_url, &config.username),
            enabled: true,
            provider: "webdav".to_string(),
            server_url: config.server_url,
            username: config.username,
            webdav_remote_dir: Some(target_norm.normalized_dir),
            last_etag: None,
            gist_id: None,
            proxy_url: None,
            last_server_seq: 0,
            last_synced_digest: None,
            last_synced_at: None,
        };
        vault.upsert_sync_target(target).await?;

        self.sync_now(
            app,
            vault,
            Some(SyncNowOptions {
                force_full: Some(true),
                target_id: None,
            }),
        )
        .await?;
        Ok(self.get_status(vault).await)
    }

    pub async fn test_gist(&self, payload: SyncGistTestPayload) -> Result<SyncGistTestResult, String> {
        test_gist_connection(&self.http, payload).await
    }

    pub async fn bind_gist(
        &self,
        app: &AppHandle,
        vault: &VaultService,
        payload: SyncGistBindPayload,
    ) -> Result<SyncStatusInfo, String> {
        if !vault.is_unlocked().await {
            return Err("请先解锁本地保险库".to_string());
        }
        let meta = vault
            .get_meta()
            .await
            .ok_or_else(|| "未找到本地保险库元数据".to_string())?;

        let provider_kind = GistProviderKind::from_str(&payload.provider)?;
        let token = payload.token.trim().to_string();
        if token.is_empty() {
            return Err(format!(
                "请输入 {} 私人令牌 (PAT)",
                provider_kind.display_name()
            ));
        }

        let test_res = test_gist_connection(
            &self.http,
            SyncGistTestPayload {
                provider: payload.provider.clone(),
                token: token.clone(),
                gist_id: payload.gist_id.clone(),
                proxy_url: payload.proxy_url.clone(),
            },
        )
        .await?;

        let resolved_gist_id = test_res
            .gist_id
            .clone()
            .or_else(|| extract_gist_id(payload.gist_id.as_deref()));
        let cleaned_proxy = payload
            .proxy_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let config = GistConnectionConfig {
            provider: provider_kind,
            token: token.clone(),
            gist_id: resolved_gist_id.clone(),
            proxy_url: cleaned_proxy.clone(),
        };

        let existing = meta.sync.effective_targets();
        let (target_id, has_other_targets) = resolve_bind_target_id(
            &existing,
            provider_kind.as_str(),
            "",
            &test_res.username,
            None,
            resolved_gist_id.as_deref(),
        );

        if let GistGetResult::Ok { bundle, .. } = fetch_gist_vault_bundle(&self.http, &config).await?
        {
            let key_ok = vault.verify_master_key_against(&bundle.key_check).await?;
            if bundle.kdf.salt != meta.kdf.salt || !key_ok {
                if let Some(mp) = payload.master_password.filter(|s| !s.is_empty()) {
                    if has_other_targets {
                        vault
                            .import_and_reencrypt_foreign_bundle(mp, &bundle)
                            .await?;
                        let next_rev = bundle.revision.max(0) + 1;
                        let fresh_meta = vault
                            .get_meta()
                            .await
                            .ok_or_else(|| "未找到保险库元数据".to_string())?;
                        let snapshot = vault.build_snapshot_map_for_upload(next_rev).await?;
                        let unified = WebDavVaultBundle {
                            format: "xiziterm-e2ee-webdav-v1".to_string(),
                            schema_version: SCHEMA_VERSION,
                            updated_at: now_ms(),
                            updated_by_device_id: fresh_meta.device_id,
                            revision: next_rev,
                            kdf: fresh_meta.kdf,
                            key_check: fresh_meta.key_check,
                            items: snapshot.items,
                        };
                        upsert_gist_vault_bundle(&self.http, &config, &unified).await?;
                    } else {
                        vault
                            .adopt_remote_kdf(mp, bundle.kdf, bundle.key_check)
                            .await?;
                    }
                } else {
                    return Err(format!(
                        "{REMOTE_MASTER_PASSWORD_REQUIRED_PREFIX}检测到该 {} Gist 中已存在加密保险库，请在下方输入该云端保险库的主密码以验证并自动合并本地与云端数据",
                        provider_kind.display_name()
                    ));
                }
            }
        }

        let secret = match provider_kind {
            GistProviderKind::Gitee => StoredSyncSecret::GiteeGist { token },
            GistProviderKind::Github => StoredSyncSecret::GithubGist { token },
        };
        self.save_target_secret(vault, &target_id, secret).await?;

        let default_url = match provider_kind {
            GistProviderKind::Gitee => "https://gitee.com".to_string(),
            GistProviderKind::Github => "https://gist.github.com".to_string(),
        };
        let target_url = test_res.gist_url.unwrap_or(default_url);
        let target = SyncTargetMeta {
            id: target_id,
            name: default_target_name(provider_kind.as_str(), &target_url, &test_res.username),
            enabled: true,
            provider: provider_kind.as_str().to_string(),
            server_url: target_url,
            username: test_res.username,
            webdav_remote_dir: None,
            last_etag: None,
            gist_id: resolved_gist_id,
            proxy_url: cleaned_proxy,
            last_server_seq: 0,
            last_synced_digest: None,
            last_synced_at: None,
        };
        vault.upsert_sync_target(target).await?;

        self.sync_now(
            app,
            vault,
            Some(SyncNowOptions {
                force_full: Some(true),
                target_id: None,
            }),
        )
        .await?;
        Ok(self.get_status(vault).await)
    }

    pub async fn test_local_dir(&self, local_dir: &str) -> Result<SyncLocalDirTestResult, String> {
        test_local_sync_dir(local_dir).await
    }

    pub async fn bind_local_dir(
        &self,
        app: &AppHandle,
        vault: &VaultService,
        payload: SyncLocalDirBindPayload,
    ) -> Result<SyncStatusInfo, String> {
        if !vault.is_unlocked().await {
            return Err("请先解锁本地保险库".to_string());
        }
        let meta = vault
            .get_meta()
            .await
            .ok_or_else(|| "未找到本地保险库元数据".to_string())?;

        let check = test_local_sync_dir(&payload.local_dir).await?;
        if !check.writable {
            return Err(check.message);
        }

        let dir_path = std::path::PathBuf::from(&check.normalized_path);
        tokio::fs::create_dir_all(&dir_path)
            .await
            .map_err(|e| format!("创建本地同步目录失败: {e}"))?;

        let existing = meta.sync.effective_targets();
        let (target_id, has_other_targets) = resolve_bind_target_id(
            &existing,
            "local-dir",
            &check.normalized_path,
            &check.detected_provider_label,
            None,
            None,
        );

        if let LocalDirGetResult::Ok {
            bundle,
            merged_conflict_files,
            ..
        } = read_local_dir_vault_bundle(&dir_path).await?
        {
            let key_ok = vault.verify_master_key_against(&bundle.key_check).await?;
            if bundle.kdf.salt != meta.kdf.salt || !key_ok {
                if let Some(mp) = payload.master_password.filter(|s| !s.is_empty()) {
                    if has_other_targets {
                        vault
                            .import_and_reencrypt_foreign_bundle(mp, &bundle)
                            .await?;
                        let next_rev = bundle.revision.max(0) + 1;
                        let fresh_meta = vault
                            .get_meta()
                            .await
                            .ok_or_else(|| "未找到保险库元数据".to_string())?;
                        let snapshot = vault.build_snapshot_map_for_upload(next_rev).await?;
                        let unified = WebDavVaultBundle {
                            format: "xiziterm-e2ee-webdav-v1".to_string(),
                            schema_version: SCHEMA_VERSION,
                            updated_at: now_ms(),
                            updated_by_device_id: fresh_meta.device_id,
                            revision: next_rev,
                            kdf: fresh_meta.kdf,
                            key_check: fresh_meta.key_check,
                            items: snapshot.items,
                        };
                        write_local_dir_vault_bundle(&dir_path, &unified, &merged_conflict_files)
                            .await?;
                    } else {
                        vault
                            .adopt_remote_kdf(mp, bundle.kdf, bundle.key_check)
                            .await?;
                    }
                } else {
                    return Err(format!(
                        "{REMOTE_MASTER_PASSWORD_REQUIRED_PREFIX}检测到该同步目录中已存在加密保险库，请在下方输入该备份的主密码以验证并自动合并本地数据"
                    ));
                }
            }
        }

        self.save_target_secret(vault, &target_id, StoredSyncSecret::LocalDir)
            .await?;

        let target = SyncTargetMeta {
            id: target_id,
            name: default_target_name(
                "local-dir",
                &check.normalized_path,
                &check.detected_provider_label,
            ),
            enabled: true,
            provider: "local-dir".to_string(),
            server_url: check.normalized_path,
            username: check.detected_provider_label,
            webdav_remote_dir: None,
            last_etag: None,
            gist_id: None,
            proxy_url: None,
            last_server_seq: 0,
            last_synced_digest: None,
            last_synced_at: None,
        };
        vault.upsert_sync_target(target).await?;

        self.sync_now(
            app,
            vault,
            Some(SyncNowOptions {
                force_full: Some(true),
                target_id: None,
            }),
        )
        .await?;
        Ok(self.get_status(vault).await)
    }

    pub async fn restore_vault_from_cloud(
        &self,
        app: &AppHandle,
        vault: &VaultService,
        payload: SyncRestorePayload,
    ) -> Result<VaultData, String> {
        vault
            .precheck_explicit_account_name(payload.account_name.as_deref())
            .await?;

        let provider = payload
            .provider
            .unwrap_or_else(|| "self-hosted".to_string());
        let target_id = Uuid::new_v4().to_string();

        if provider == "gitee-gist" || provider == "github-gist" {
            let provider_kind = GistProviderKind::from_str(&provider)?;
            let token = payload.token.unwrap_or_default().trim().to_string();
            if token.is_empty() {
                return Err(format!(
                    "请输入 {} 私人令牌 (PAT)",
                    provider_kind.display_name()
                ));
            }
            let cleaned_proxy = payload
                .proxy_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let test_res = test_gist_connection(
                &self.http,
                SyncGistTestPayload {
                    provider: provider.clone(),
                    token: token.clone(),
                    gist_id: payload.gist_id.clone(),
                    proxy_url: cleaned_proxy.clone(),
                },
            )
            .await?;
            let config = GistConnectionConfig {
                provider: provider_kind,
                token: token.clone(),
                gist_id: test_res
                    .gist_id
                    .clone()
                    .or_else(|| extract_gist_id(payload.gist_id.as_deref())),
                proxy_url: cleaned_proxy.clone(),
            };
            let GistGetResult::Ok {
                gist_id,
                gist_url,
                version_tag,
                bundle,
            } = fetch_gist_vault_bundle(&self.http, &config).await?
            else {
                return Err(format!(
                    "未在 {} 账号下找到加密保险库备份文件 (xiziterm-vault.enc.json)",
                    provider_kind.display_name()
                ));
            };

            let target_name =
                default_target_name(provider_kind.as_str(), &gist_url, &test_res.username);

            self.on_vault_locked().await;
            let created_id = vault
                .initialize_from_remote(RemoteInitParams {
                    account_name: payload.account_name.clone(),
                    master_password: payload.master_password,
                    kdf: bundle.kdf,
                    key_check: bundle.key_check,
                    target_id: target_id.clone(),
                    target_name,
                    provider: provider_kind.as_str().to_string(),
                    server_url: gist_url,
                    username: test_res.username,
                    webdav_remote_dir: None,
                    gist_id: Some(gist_id),
                    proxy_url: cleaned_proxy,
                })
                .await?;

            let finalize_res: Result<(), String> = async {
                let secret = match provider_kind {
                    GistProviderKind::Gitee => StoredSyncSecret::GiteeGist { token },
                    GistProviderKind::Github => StoredSyncSecret::GithubGist { token },
                };
                self.save_target_secret(vault, &target_id, secret).await?;
                vault.merge_snapshot_envelopes(&bundle.items).await?;
                let digest = vault.compute_envelopes_digest().await?;
                vault
                    .update_sync_target_cursor(
                        &target_id,
                        bundle.revision,
                        version_tag,
                        Some(digest),
                        now_ms(),
                        None,
                        None,
                    )
                    .await?;
                Ok(())
            }
            .await;

            if let Err(err) = finalize_res {
                self.clear_all_secrets(vault).await;
                let _ = vault.delete_account(&created_id).await;
                return Err(err);
            }

            {
                let mut rt = self.runtime.write().await;
                rt.state = "synced".to_string();
                rt.last_error = None;
                rt.target_states.insert(
                    target_id,
                    TargetRuntimeStatus {
                        state: "synced".to_string(),
                        last_error: None,
                    },
                );
                rt.state_seq += 1;
            }
            self.emit_state(app, vault, true).await;
            return vault.get_active_data().await;
        }

        if provider == "local-dir" {
            let raw_dir = payload
                .local_dir
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&payload.server_url)
                .trim()
                .to_string();
            if raw_dir.is_empty() {
                return Err("请选择或输入本地云盘同步目录路径".to_string());
            }
            let dir_path = std::path::PathBuf::from(&raw_dir);
            let LocalDirGetResult::Ok {
                bundle,
                fingerprint,
                merged_conflict_files,
            } = read_local_dir_vault_bundle(&dir_path).await?
            else {
                return Err(format!(
                    "在目录 {} 中未找到加密保险库文件 (xiziterm-vault.enc.json)",
                    dir_path.to_string_lossy()
                ));
            };
            let label = infer_cloud_drive_label(&dir_path);
            let dir_str = dir_path.to_string_lossy().to_string();
            let target_name = default_target_name("local-dir", &dir_str, &label);

            self.on_vault_locked().await;
            let created_id = vault
                .initialize_from_remote(RemoteInitParams {
                    account_name: payload.account_name.clone(),
                    master_password: payload.master_password,
                    kdf: bundle.kdf,
                    key_check: bundle.key_check,
                    target_id: target_id.clone(),
                    target_name,
                    provider: "local-dir".to_string(),
                    server_url: dir_str,
                    username: label,
                    webdav_remote_dir: None,
                    gist_id: None,
                    proxy_url: None,
                })
                .await?;

            let finalize_res: Result<(), String> = async {
                self.save_target_secret(vault, &target_id, StoredSyncSecret::LocalDir)
                    .await?;
                vault.merge_snapshot_envelopes(&bundle.items).await?;
                let (rev, fp) = if !merged_conflict_files.is_empty() {
                    let meta = vault
                        .get_meta()
                        .await
                        .ok_or_else(|| "未找到保险库元数据".to_string())?;
                    let next_rev = bundle.revision.max(0) + 1;
                    let snapshot = vault.build_snapshot_map_for_upload(next_rev).await?;
                    let merged_bundle = WebDavVaultBundle {
                        format: "xiziterm-e2ee-webdav-v1".to_string(),
                        schema_version: SCHEMA_VERSION,
                        updated_at: now_ms(),
                        updated_by_device_id: meta.device_id,
                        revision: next_rev,
                        kdf: meta.kdf,
                        key_check: meta.key_check,
                        items: snapshot.items,
                    };
                    let new_fp = write_local_dir_vault_bundle(
                        &dir_path,
                        &merged_bundle,
                        &merged_conflict_files,
                    )
                    .await?;
                    vault.clear_all_dirty_flags(next_rev).await?;
                    (next_rev, new_fp)
                } else {
                    (bundle.revision, fingerprint)
                };
                let digest = vault.compute_envelopes_digest().await?;
                vault
                    .update_sync_target_cursor(
                        &target_id,
                        rev,
                        Some(fp),
                        Some(digest),
                        now_ms(),
                        None,
                        None,
                    )
                    .await?;
                Ok(())
            }
            .await;

            if let Err(err) = finalize_res {
                self.clear_all_secrets(vault).await;
                let _ = vault.delete_account(&created_id).await;
                return Err(err);
            }

            {
                let mut rt = self.runtime.write().await;
                rt.state = "synced".to_string();
                rt.last_error = None;
                rt.target_states.insert(
                    target_id,
                    TargetRuntimeStatus {
                        state: "synced".to_string(),
                        last_error: None,
                    },
                );
                rt.state_seq += 1;
            }
            self.emit_state(app, vault, true).await;
            return vault.get_active_data().await;
        }

        if provider == "webdav" {
            let username = payload.username.unwrap_or_default().trim().to_string();
            let password = payload.password.unwrap_or_default();
            if username.is_empty() || password.is_empty() {
                return Err("请输入 WebDAV 账号和应用密码".to_string());
            }
            let remote_dir = payload
                .webdav_remote_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("/XiZiTerm")
                .to_string();

            let config = WebDavConnectionConfig {
                server_url: payload.server_url.trim().to_string(),
                username: username.clone(),
                password: password.clone(),
                remote_dir,
            };

            let target_norm = normalize_webdav_target(&config.server_url, &config.remote_dir)?;
            let WebDavGetResult::Ok { bundle, etag } =
                get_webdav_vault_bundle(&self.http, &config, None).await?
            else {
                return Err(format!(
                    "在 WebDAV 目录 {} 中未找到加密保险库文件 (xiziterm-vault.enc.json)",
                    target_norm.normalized_dir
                ));
            };

            let target_name = default_target_name("webdav", &config.server_url, &username);

            self.on_vault_locked().await;
            let created_id = vault
                .initialize_from_remote(RemoteInitParams {
                    account_name: payload.account_name.clone(),
                    master_password: payload.master_password,
                    kdf: bundle.kdf,
                    key_check: bundle.key_check,
                    target_id: target_id.clone(),
                    target_name,
                    provider: "webdav".to_string(),
                    server_url: config.server_url,
                    username,
                    webdav_remote_dir: Some(target_norm.normalized_dir),
                    gist_id: None,
                    proxy_url: None,
                })
                .await?;

            let finalize_res: Result<(), String> = async {
                self.save_target_secret(vault, &target_id, StoredSyncSecret::Webdav { password })
                    .await?;
                vault.merge_snapshot_envelopes(&bundle.items).await?;
                let digest = vault.compute_envelopes_digest().await?;
                vault
                    .update_sync_target_cursor(
                        &target_id,
                        bundle.revision,
                        etag,
                        Some(digest),
                        now_ms(),
                        None,
                        None,
                    )
                    .await?;
                Ok(())
            }
            .await;

            if let Err(err) = finalize_res {
                self.clear_all_secrets(vault).await;
                let _ = vault.delete_account(&created_id).await;
                return Err(err);
            }

            {
                let mut rt = self.runtime.write().await;
                rt.state = "synced".to_string();
                rt.last_error = None;
                rt.target_states.insert(
                    target_id,
                    TargetRuntimeStatus {
                        state: "synced".to_string(),
                        last_error: None,
                    },
                );
                rt.state_seq += 1;
            }
            self.emit_state(app, vault, true).await;
            return vault.get_active_data().await;
        }

        let base = normalize_server_url(&payload.server_url)?;
        let (token, username, kdf, key_check) = if payload.mode == "token" {
            let tok = payload.token.unwrap_or_default().trim().to_string();
            if tok.is_empty() {
                return Err("请输入认证 Token".to_string());
            }
            let me: SyncMeResponse = http_json(
                &self.http,
                Method::GET,
                &format!("{base}/api/auth/me"),
                Some(&tok),
                None,
                15_000,
            )
            .await?;
            (tok, me.username, me.kdf, me.key_check)
        } else {
            let auth: SyncAuthResponse = http_json(
                &self.http,
                Method::POST,
                &format!("{base}/api/auth/login"),
                None,
                Some(serde_json::json!({
                    "username": payload.username.unwrap_or_default().trim(),
                    "password": payload.password.unwrap_or_default(),
                    "deviceId": "restore-device",
                })),
                15_000,
            )
            .await?;
            (auth.token, auth.username, auth.kdf, auth.key_check)
        };

        let target_name = default_target_name("self-hosted", &base, &username);

        self.on_vault_locked().await;
        let created_id = vault
            .initialize_from_remote(RemoteInitParams {
                account_name: payload.account_name,
                master_password: payload.master_password,
                kdf,
                key_check,
                target_id: target_id.clone(),
                target_name,
                provider: "self-hosted".to_string(),
                server_url: base,
                username,
                webdav_remote_dir: None,
                gist_id: None,
                proxy_url: None,
            })
            .await?;

        let finalize_res: Result<(), String> = async {
            self.save_target_secret(vault, &target_id, StoredSyncSecret::SelfHosted { token })
                .await?;
            self.sync_now(
                app,
                vault,
                Some(SyncNowOptions {
                    force_full: Some(true),
                    target_id: Some(target_id),
                }),
            )
            .await?;
            Ok(())
        }
        .await;

        if let Err(err) = finalize_res {
            self.clear_all_secrets(vault).await;
            let _ = vault.delete_account(&created_id).await;
            return Err(err);
        }

        vault.get_active_data().await
    }

    pub async fn update_options(
        &self,
        app: &AppHandle,
        vault: &VaultService,
        patch: SyncOptionsPatch,
    ) -> Result<SyncStatusInfo, String> {
        vault
            .update_sync_meta(SyncMetaPatch {
                auto_sync_on_unlock: patch.auto_sync_on_unlock,
                auto_push_on_change: patch.auto_push_on_change,
                ..Default::default()
            })
            .await?;
        self.runtime.write().await.state_seq += 1;
        self.emit_state(app, vault, false).await;
        Ok(self.get_status(vault).await)
    }

    pub async fn toggle_target(
        &self,
        app: &AppHandle,
        vault: &VaultService,
        target_id: &str,
        enabled: bool,
    ) -> Result<SyncStatusInfo, String> {
        vault.set_sync_target_enabled(target_id, enabled).await?;
        {
            let mut rt = self.runtime.write().await;
            if enabled {
                rt.target_states.insert(
                    target_id.to_string(),
                    TargetRuntimeStatus {
                        state: "idle".to_string(),
                        last_error: None,
                    },
                );
            } else {
                rt.target_states.insert(
                    target_id.to_string(),
                    TargetRuntimeStatus {
                        state: "idle".to_string(),
                        last_error: None,
                    },
                );
            }
            rt.state_seq += 1;
        }
        self.emit_state(app, vault, false).await;
        Ok(self.get_status(vault).await)
    }

    pub async fn remove_target(
        &self,
        app: &AppHandle,
        vault: &VaultService,
        target_id: &str,
    ) -> Result<SyncStatusInfo, String> {
        let meta = vault.get_meta().await;
        if let Some(m) = meta {
            if let Some(target) = m
                .sync
                .effective_targets()
                .into_iter()
                .find(|t| t.id == target_id)
            {
                if target.provider == "self-hosted" && !target.server_url.is_empty() {
                    if let Some(StoredSyncSecret::SelfHosted { token }) =
                        self.load_target_secret(vault, target_id).await
                    {
                        if !token.is_empty() {
                            let _ = http_json::<serde_json::Value>(
                                &self.http,
                                Method::POST,
                                &format!("{}/api/auth/logout", target.server_url),
                                Some(&token),
                                None,
                                4_000,
                            )
                            .await;
                        }
                    }
                }
            }
        }

        vault.remove_sync_target(target_id).await?;
        let _ = self.remove_target_secret(vault, target_id).await;
        {
            let mut rt = self.runtime.write().await;
            rt.target_states.remove(target_id);
            rt.last_error = None;
            rt.state = "idle".to_string();
            rt.state_seq += 1;
        }
        self.emit_state(app, vault, false).await;
        Ok(self.get_status(vault).await)
    }

    pub async fn disconnect(
        &self,
        app: &AppHandle,
        vault: &VaultService,
    ) -> Result<SyncStatusInfo, String> {
        self.debounce_gen.fetch_add(1, Ordering::SeqCst);
        let meta = vault.get_meta().await;
        let secrets = self.load_secrets_map(vault).await;

        if let Some(m) = meta {
            for target in m.sync.effective_targets() {
                if target.provider == "self-hosted" && !target.server_url.is_empty() {
                    if let Some(StoredSyncSecret::SelfHosted { token }) = secrets.get(&target.id) {
                        if !token.is_empty() {
                            let _ = http_json::<serde_json::Value>(
                                &self.http,
                                Method::POST,
                                &format!("{}/api/auth/logout", target.server_url),
                                Some(token),
                                None,
                                4_000,
                            )
                            .await;
                        }
                    }
                }
                let _ = vault.remove_sync_target(&target.id).await;
            }
        }

        self.clear_all_secrets(vault).await;
        vault
            .update_sync_meta(SyncMetaPatch {
                enabled: Some(false),
                webdav_last_etag: Some(None),
                gist_id: Some(None),
                proxy_url: Some(None),
                last_server_seq: Some(0),
                ..Default::default()
            })
            .await?;

        {
            let mut rt = self.runtime.write().await;
            rt.state = "idle".to_string();
            rt.last_error = None;
            rt.target_states.clear();
            rt.state_seq += 1;
        }
        self.emit_state(app, vault, false).await;
        Ok(self.get_status(vault).await)
    }

    /// Core multi-target two-pass convergence sync (usable directly in unit tests without AppHandle).
    pub async fn run_multi_target_sync_core(
        &self,
        vault: &VaultService,
        options: Option<SyncNowOptions>,
    ) -> Result<(SyncRunResult, Option<String>), String> {
        let _guard = self.sync_lock.lock().await;
        if !vault.is_unlocked().await {
            return Err("保险库处于锁定状态，无法执行同步".to_string());
        }
        let meta = vault
            .get_meta()
            .await
            .ok_or_else(|| "尚未配置云同步服务".to_string())?;

        let force_full = options.as_ref().and_then(|o| o.force_full).unwrap_or(false);
        let only_target_id = options.as_ref().and_then(|o| o.target_id.clone());

        let effective = meta.sync.effective_targets();
        let selected: Vec<SyncTargetMeta> = if let Some(ref tid) = only_target_id {
            let found = effective
                .into_iter()
                .find(|t| &t.id == tid)
                .ok_or_else(|| "未找到指定的同步节点".to_string())?;
            vec![found]
        } else {
            effective.into_iter().filter(|t| t.enabled).collect()
        };

        if selected.is_empty() {
            return Err("尚未配置或启用任何云同步节点".to_string());
        }

        {
            let mut rt = self.runtime.write().await;
            rt.state = "syncing".to_string();
            rt.last_error = None;
            for t in &selected {
                rt.target_states.insert(
                    t.id.clone(),
                    TargetRuntimeStatus {
                        state: "syncing".to_string(),
                        last_error: None,
                    },
                );
            }
            rt.state_seq += 1;
        }

        let mut total_pulled = 0usize;
        let mut total_pushed = 0usize;
        let mut total_conflict = 0usize;
        let mut max_seq = 0i64;
        let mut succeeded_ids: Vec<String> = Vec::new();
        let mut errors: Vec<(String, String)> = Vec::new();

        // Pass 1: Fan-in merge & initial push across all selected targets with fault isolation
        for t in &selected {
            let digest_before = vault.compute_envelopes_digest().await?;
            let needs_catchup =
                force_full || t.last_synced_digest.as_deref() != Some(digest_before.as_str());

            match self
                .sync_single_target(vault, t, force_full, needs_catchup)
                .await
            {
                Ok(res) => {
                    total_pulled += res.pulled_count;
                    total_pushed += res.pushed_count;
                    total_conflict += res.conflict_count;
                    max_seq = max_seq.max(res.latest_seq);
                    succeeded_ids.push(t.id.clone());

                    let mut rt = self.runtime.write().await;
                    rt.target_states.insert(
                        t.id.clone(),
                        TargetRuntimeStatus {
                            state: "synced".to_string(),
                            last_error: None,
                        },
                    );
                    rt.state_seq += 1;
                }
                Err(err_msg) => {
                    errors.push((t.name.clone(), err_msg.clone()));
                    let mut rt = self.runtime.write().await;
                    rt.target_states.insert(
                        t.id.clone(),
                        TargetRuntimeStatus {
                            state: "error".to_string(),
                            last_error: Some(err_msg),
                        },
                    );
                    rt.state_seq += 1;
                }
            }
        }

        // Pass 2: Fan-out convergence for any healthy target that fell behind during Pass 1
        if only_target_id.is_none() && succeeded_ids.len() >= 2 {
            let digest_after_pass1 = vault.compute_envelopes_digest().await?;
            let latest_targets = vault
                .get_meta()
                .await
                .map(|m| m.sync.effective_targets())
                .unwrap_or_default();

            for t in latest_targets {
                if !succeeded_ids.contains(&t.id) {
                    continue;
                }
                if t.last_synced_digest.as_deref() == Some(digest_after_pass1.as_str()) {
                    continue;
                }
                match self.sync_single_target(vault, &t, false, true).await {
                    Ok(res) => {
                        total_pulled += res.pulled_count;
                        total_pushed += res.pushed_count;
                        total_conflict += res.conflict_count;
                        max_seq = max_seq.max(res.latest_seq);
                    }
                    Err(err_msg) => {
                        errors.push((t.name.clone(), err_msg.clone()));
                        let mut rt = self.runtime.write().await;
                        rt.target_states.insert(
                            t.id.clone(),
                            TargetRuntimeStatus {
                                state: "error".to_string(),
                                last_error: Some(err_msg),
                            },
                        );
                        rt.state_seq += 1;
                    }
                }
            }
        }

        if !succeeded_ids.is_empty() {
            vault.clear_all_dirty_flags(max_seq.max(1)).await?;
        }

        let synced_at = now_ms();
        if succeeded_ids.is_empty() {
            let first_err = errors
                .first()
                .map(|(name, e)| format!("{name}: {e}"))
                .unwrap_or_else(|| "所有云同步节点均同步失败".to_string());
            let mut rt = self.runtime.write().await;
            rt.state = "error".to_string();
            rt.last_error = Some(first_err.clone());
            rt.state_seq += 1;
            return Err(first_err);
        }

        let partial_warning = if !errors.is_empty() {
            let total_count = succeeded_ids.len() + errors.len();
            Some(format!(
                "部分冗余节点异常 (成功 {}/{}): {} - {}",
                succeeded_ids.len(),
                total_count,
                errors[0].0,
                errors[0].1
            ))
        } else {
            None
        };

        {
            let mut rt = self.runtime.write().await;
            rt.state = "synced".to_string();
            rt.last_error = partial_warning.clone();
            rt.state_seq += 1;
        }

        Ok((
            SyncRunResult {
                pulled_count: total_pulled,
                pushed_count: total_pushed,
                conflict_count: total_conflict,
                latest_seq: max_seq,
                synced_at,
            },
            partial_warning,
        ))
    }

    pub async fn sync_now(
        &self,
        app: &AppHandle,
        vault: &VaultService,
        options: Option<SyncNowOptions>,
    ) -> Result<SyncRunResult, String> {
        // Emit syncing transition quickly for UI responsiveness
        if vault.is_unlocked().await {
            if let Some(meta) = vault.get_meta().await {
                if !meta.sync.effective_targets().is_empty() {
                    {
                        let mut rt = self.runtime.write().await;
                        rt.state = "syncing".to_string();
                        rt.last_error = None;
                        rt.state_seq += 1;
                    }
                    self.emit_state(app, vault, false).await;
                }
            }
        }

        let res = self.run_multi_target_sync_core(vault, options).await;
        match res {
            Ok((outcome, _warning)) => {
                self.emit_state(
                    app,
                    vault,
                    outcome.pulled_count > 0 || outcome.conflict_count > 0,
                )
                .await;
                Ok(outcome)
            }
            Err(err_msg) => {
                self.emit_state(app, vault, false).await;
                Err(err_msg)
            }
        }
    }

    async fn sync_single_target(
        &self,
        vault: &VaultService,
        target: &SyncTargetMeta,
        force_full: bool,
        needs_catchup: bool,
    ) -> Result<SyncRunResult, String> {
        match target.provider.as_str() {
            "webdav" => {
                self.execute_webdav_target(vault, target, force_full, needs_catchup)
                    .await
            }
            "gitee-gist" | "github-gist" => {
                self.execute_gist_target(vault, target, force_full, needs_catchup)
                    .await
            }
            "local-dir" => {
                self.execute_local_dir_target(vault, target, force_full, needs_catchup)
                    .await
            }
            _ => {
                self.execute_self_hosted_target(vault, target, force_full, needs_catchup)
                    .await
            }
        }
    }

    async fn execute_self_hosted_target(
        &self,
        vault: &VaultService,
        target: &SyncTargetMeta,
        force_full: bool,
        needs_catchup: bool,
    ) -> Result<SyncRunResult, String> {
        let Some(StoredSyncSecret::SelfHosted { token }) =
            self.load_target_secret(vault, &target.id).await
        else {
            return Err("缺少认证 Token，请重新登录云同步账号".to_string());
        };
        if token.is_empty() {
            return Err("缺少认证 Token，请重新登录云同步账号".to_string());
        }

        let base = &target.server_url;
        let since_seq = if force_full {
            0
        } else {
            target.last_server_seq
        };

        let pull_res: SyncPullResponse = http_json(
            &self.http,
            Method::GET,
            &format!("{base}/api/sync/pull?sinceSeq={since_seq}"),
            Some(&token),
            None,
            15_000,
        )
        .await?;

        let mut pulled_count = 0usize;
        let mut conflict_count = 0usize;

        if !pull_res.items.is_empty() {
            let (applied, conflicts) = vault.apply_remote_envelopes_only(&pull_res.items).await?;
            pulled_count += applied;
            conflict_count += conflicts;
        }

        let mut final_seq = target.last_server_seq.max(pull_res.latest_seq);
        let to_push = vault
            .get_envelopes_for_push(force_full || needs_catchup)
            .await?;
        let mut pushed_count = 0usize;

        if !to_push.is_empty() {
            #[derive(Serialize)]
            #[serde(rename_all = "camelCase")]
            struct PushBody<T> {
                base_seq: i64,
                items: T,
            }

            let push_val = serde_json::to_value(PushBody {
                base_seq: pull_res.latest_seq,
                items: to_push,
            })
            .map_err(|e| e.to_string())?;

            let push_res: SyncPushResponse = http_json(
                &self.http,
                Method::POST,
                &format!("{base}/api/sync/push"),
                Some(&token),
                Some(push_val),
                20_000,
            )
            .await?;

            pushed_count = push_res.accepted.len();
            final_seq = final_seq.max(push_res.accepted_seq);

            if !push_res.accepted.is_empty() {
                vault
                    .mark_envelopes_accepted_only(&push_res.accepted)
                    .await?;
            }
            if !push_res.conflicts.is_empty() {
                let (applied, conflicts) = vault
                    .apply_remote_envelopes_only(&push_res.conflicts)
                    .await?;
                pulled_count += applied;
                conflict_count += conflicts;
            }
        }

        let synced_at = now_ms();
        let digest = vault.compute_envelopes_digest().await?;
        vault
            .update_sync_target_cursor(
                &target.id,
                final_seq,
                None,
                Some(digest),
                synced_at,
                None,
                None,
            )
            .await?;

        Ok(SyncRunResult {
            pulled_count,
            pushed_count,
            conflict_count,
            latest_seq: final_seq,
            synced_at,
        })
    }

    async fn execute_webdav_target(
        &self,
        vault: &VaultService,
        target: &SyncTargetMeta,
        force_full: bool,
        needs_catchup: bool,
    ) -> Result<SyncRunResult, String> {
        let Some(StoredSyncSecret::Webdav { password }) =
            self.load_target_secret(vault, &target.id).await
        else {
            return Err("缺少 WebDAV 密码凭据，请重新绑定 WebDAV 同步".to_string());
        };
        if password.is_empty() {
            return Err("缺少 WebDAV 密码凭据，请重新绑定 WebDAV 同步".to_string());
        }

        let mut total_pulled = 0usize;
        let mut total_conflict = 0usize;

        for attempt in 0..2 {
            let current_meta = vault
                .get_meta()
                .await
                .ok_or_else(|| "未找到保险库元数据".to_string())?;
            let config = WebDavConnectionConfig {
                server_url: target.server_url.clone(),
                username: target.username.clone(),
                password: password.clone(),
                remote_dir: target
                    .webdav_remote_dir
                    .clone()
                    .unwrap_or_else(|| "/XiZiTerm".to_string()),
            };

            let cached_etag = if !force_full && !needs_catchup && attempt == 0 {
                target.last_etag.as_deref()
            } else {
                None
            };

            match get_webdav_vault_bundle(&self.http, &config, cached_etag).await? {
                WebDavGetResult::NotModified => {
                    let synced_at = now_ms();
                    let digest = vault.compute_envelopes_digest().await?;
                    vault
                        .update_sync_target_cursor(
                            &target.id,
                            target.last_server_seq,
                            target.last_etag.clone(),
                            Some(digest),
                            synced_at,
                            None,
                            None,
                        )
                        .await?;
                    return Ok(SyncRunResult {
                        pulled_count: total_pulled,
                        pushed_count: 0,
                        conflict_count: total_conflict,
                        latest_seq: target.last_server_seq,
                        synced_at,
                    });
                }
                WebDavGetResult::NotFound => {
                    let next_rev = 1i64;
                    let snapshot = vault.build_snapshot_map_for_upload(next_rev).await?;
                    let total_items = snapshot.items.len();
                    let bundle = WebDavVaultBundle {
                        format: "xiziterm-e2ee-webdav-v1".to_string(),
                        schema_version: SCHEMA_VERSION,
                        updated_at: now_ms(),
                        updated_by_device_id: current_meta.device_id,
                        revision: next_rev,
                        kdf: current_meta.kdf,
                        key_check: current_meta.key_check,
                        items: snapshot.items,
                    };
                    let new_etag =
                        put_webdav_vault_bundle(&self.http, &config, &bundle, None, None)
                            .await
                            .map_err(|e| match e {
                                WebDavPutError::Conflict => "WebDAV 并发写入冲突".to_string(),
                                WebDavPutError::Other(m) => m,
                            })?;
                    let synced_at = now_ms();
                    let digest = vault.compute_envelopes_digest().await?;
                    vault
                        .update_sync_target_cursor(
                            &target.id,
                            next_rev,
                            new_etag,
                            Some(digest),
                            synced_at,
                            None,
                            None,
                        )
                        .await?;
                    return Ok(SyncRunResult {
                        pulled_count: total_pulled,
                        pushed_count: total_items,
                        conflict_count: total_conflict,
                        latest_seq: next_rev,
                        synced_at,
                    });
                }
                WebDavGetResult::Ok {
                    bundle: remote_bundle,
                    etag,
                } => {
                    let key_ok = vault
                        .verify_master_key_against(&remote_bundle.key_check)
                        .await?;
                    if remote_bundle.kdf.salt != current_meta.kdf.salt || !key_ok {
                        return Err(
                            "WebDAV 远端保险库的加密盐值或主密码与本机不一致，已中止同步以保护数据安全"
                                .to_string(),
                        );
                    }

                    let merged = vault.merge_snapshot_envelopes(&remote_bundle.items).await?;
                    total_pulled += merged.pulled_count;
                    total_conflict += merged.conflict_count;

                    if !force_full && !needs_catchup && !merged.needs_push {
                        let synced_at = now_ms();
                        let digest = vault.compute_envelopes_digest().await?;
                        vault
                            .update_sync_target_cursor(
                                &target.id,
                                remote_bundle.revision,
                                etag,
                                Some(digest),
                                synced_at,
                                None,
                                None,
                            )
                            .await?;
                        return Ok(SyncRunResult {
                            pulled_count: total_pulled,
                            pushed_count: 0,
                            conflict_count: total_conflict,
                            latest_seq: remote_bundle.revision,
                            synced_at,
                        });
                    }

                    let next_rev = remote_bundle.revision.max(0) + 1;
                    let snapshot = vault.build_snapshot_map_for_upload(next_rev).await?;
                    let total_items = snapshot.items.len();
                    let updated_bundle = WebDavVaultBundle {
                        format: "xiziterm-e2ee-webdav-v1".to_string(),
                        schema_version: SCHEMA_VERSION,
                        updated_at: now_ms(),
                        updated_by_device_id: current_meta.device_id,
                        revision: next_rev,
                        kdf: current_meta.kdf,
                        key_check: current_meta.key_check,
                        items: snapshot.items,
                    };

                    match put_webdav_vault_bundle(
                        &self.http,
                        &config,
                        &updated_bundle,
                        etag.as_deref(),
                        Some(remote_bundle.revision),
                    )
                    .await
                    {
                        Ok(new_etag) => {
                            let synced_at = now_ms();
                            let digest = vault.compute_envelopes_digest().await?;
                            vault
                                .update_sync_target_cursor(
                                    &target.id,
                                    next_rev,
                                    new_etag,
                                    Some(digest),
                                    synced_at,
                                    None,
                                    None,
                                )
                                .await?;
                            let pushed = if snapshot.pushed_count > 0 {
                                snapshot.pushed_count
                            } else if force_full || needs_catchup {
                                total_items
                            } else {
                                0
                            };
                            return Ok(SyncRunResult {
                                pulled_count: total_pulled,
                                pushed_count: pushed,
                                conflict_count: total_conflict,
                                latest_seq: next_rev,
                                synced_at,
                            });
                        }
                        Err(WebDavPutError::Conflict) if attempt == 0 => {
                            continue;
                        }
                        Err(WebDavPutError::Conflict) => {
                            return Err("WebDAV 并发写入冲突重试失败，请稍后再试".to_string());
                        }
                        Err(WebDavPutError::Other(m)) => {
                            return Err(m);
                        }
                    }
                }
            }
        }

        Err("WebDAV 并发写入冲突重试失败，请稍后再试".to_string())
    }

    async fn execute_gist_target(
        &self,
        vault: &VaultService,
        target: &SyncTargetMeta,
        force_full: bool,
        needs_catchup: bool,
    ) -> Result<SyncRunResult, String> {
        let provider = GistProviderKind::from_str(&target.provider)?;
        let token = match self.load_target_secret(vault, &target.id).await {
            Some(StoredSyncSecret::GiteeGist { token })
                if provider == GistProviderKind::Gitee && !token.is_empty() =>
            {
                token
            }
            Some(StoredSyncSecret::GithubGist { token })
                if provider == GistProviderKind::Github && !token.is_empty() =>
            {
                token
            }
            _ => {
                return Err(format!(
                    "缺少 {} 私人令牌凭据，请重新绑定同步",
                    provider.display_name()
                ));
            }
        };

        let current_meta = vault
            .get_meta()
            .await
            .ok_or_else(|| "未找到保险库元数据".to_string())?;
        let config = GistConnectionConfig {
            provider,
            token,
            gist_id: target.gist_id.clone(),
            proxy_url: target.proxy_url.clone(),
        };

        match fetch_gist_vault_bundle(&self.http, &config).await? {
            GistGetResult::NotFound { resolved_gist_id } => {
                let next_rev = 1i64;
                let snapshot = vault.build_snapshot_map_for_upload(next_rev).await?;
                let total_items = snapshot.items.len();
                let bundle = WebDavVaultBundle {
                    format: "xiziterm-e2ee-webdav-v1".to_string(),
                    schema_version: SCHEMA_VERSION,
                    updated_at: now_ms(),
                    updated_by_device_id: current_meta.device_id,
                    revision: next_rev,
                    kdf: current_meta.kdf,
                    key_check: current_meta.key_check,
                    items: snapshot.items,
                };
                let upsert_config = GistConnectionConfig {
                    gist_id: resolved_gist_id.or(config.gist_id),
                    ..config
                };
                let outcome =
                    upsert_gist_vault_bundle(&self.http, &upsert_config, &bundle).await?;
                let synced_at = now_ms();
                let digest = vault.compute_envelopes_digest().await?;
                vault
                    .update_sync_target_cursor(
                        &target.id,
                        next_rev,
                        outcome.version_tag,
                        Some(digest),
                        synced_at,
                        Some(outcome.gist_id),
                        Some(outcome.gist_url),
                    )
                    .await?;
                Ok(SyncRunResult {
                    pulled_count: 0,
                    pushed_count: total_items,
                    conflict_count: 0,
                    latest_seq: next_rev,
                    synced_at,
                })
            }
            GistGetResult::Ok {
                gist_id,
                gist_url,
                version_tag,
                bundle: remote_bundle,
            } => {
                let key_ok = vault
                    .verify_master_key_against(&remote_bundle.key_check)
                    .await?;
                if remote_bundle.kdf.salt != current_meta.kdf.salt || !key_ok {
                    return Err(format!(
                        "{} 远端保险库的加密盐值或主密码与本机不一致，已中止同步以保护数据安全",
                        provider.display_name()
                    ));
                }

                let merged = vault.merge_snapshot_envelopes(&remote_bundle.items).await?;
                if !force_full && !needs_catchup && !merged.needs_push {
                    let synced_at = now_ms();
                    let digest = vault.compute_envelopes_digest().await?;
                    vault
                        .update_sync_target_cursor(
                            &target.id,
                            remote_bundle.revision,
                            version_tag,
                            Some(digest),
                            synced_at,
                            Some(gist_id),
                            Some(gist_url),
                        )
                        .await?;
                    return Ok(SyncRunResult {
                        pulled_count: merged.pulled_count,
                        pushed_count: 0,
                        conflict_count: merged.conflict_count,
                        latest_seq: remote_bundle.revision,
                        synced_at,
                    });
                }

                let next_rev = remote_bundle.revision.max(0) + 1;
                let snapshot = vault.build_snapshot_map_for_upload(next_rev).await?;
                let total_items = snapshot.items.len();
                let updated_bundle = WebDavVaultBundle {
                    format: "xiziterm-e2ee-webdav-v1".to_string(),
                    schema_version: SCHEMA_VERSION,
                    updated_at: now_ms(),
                    updated_by_device_id: current_meta.device_id,
                    revision: next_rev,
                    kdf: current_meta.kdf,
                    key_check: current_meta.key_check,
                    items: snapshot.items,
                };
                let upsert_config = GistConnectionConfig {
                    gist_id: Some(gist_id),
                    ..config
                };
                let outcome =
                    upsert_gist_vault_bundle(&self.http, &upsert_config, &updated_bundle).await?;
                let synced_at = now_ms();
                let digest = vault.compute_envelopes_digest().await?;
                vault
                    .update_sync_target_cursor(
                        &target.id,
                        next_rev,
                        outcome.version_tag,
                        Some(digest),
                        synced_at,
                        Some(outcome.gist_id),
                        Some(outcome.gist_url),
                    )
                    .await?;
                let pushed = if snapshot.pushed_count > 0 {
                    snapshot.pushed_count
                } else if force_full || needs_catchup {
                    total_items
                } else {
                    0
                };
                Ok(SyncRunResult {
                    pulled_count: merged.pulled_count,
                    pushed_count: pushed,
                    conflict_count: merged.conflict_count,
                    latest_seq: next_rev,
                    synced_at,
                })
            }
        }
    }

    async fn execute_local_dir_target(
        &self,
        vault: &VaultService,
        target: &SyncTargetMeta,
        force_full: bool,
        needs_catchup: bool,
    ) -> Result<SyncRunResult, String> {
        let current_meta = vault
            .get_meta()
            .await
            .ok_or_else(|| "未找到保险库元数据".to_string())?;
        let dir_str = target.server_url.trim().to_string();
        if dir_str.is_empty() {
            return Err("未配置本地云盘同步目录".to_string());
        }
        let dir_path = std::path::PathBuf::from(&dir_str);

        match read_local_dir_vault_bundle(&dir_path).await? {
            LocalDirGetResult::NotFound => {
                let next_rev = 1i64;
                let snapshot = vault.build_snapshot_map_for_upload(next_rev).await?;
                let total_items = snapshot.items.len();
                let bundle = WebDavVaultBundle {
                    format: "xiziterm-e2ee-webdav-v1".to_string(),
                    schema_version: SCHEMA_VERSION,
                    updated_at: now_ms(),
                    updated_by_device_id: current_meta.device_id,
                    revision: next_rev,
                    kdf: current_meta.kdf,
                    key_check: current_meta.key_check,
                    items: snapshot.items,
                };
                let fp = write_local_dir_vault_bundle(&dir_path, &bundle, &[]).await?;
                let synced_at = now_ms();
                let digest = vault.compute_envelopes_digest().await?;
                vault
                    .update_sync_target_cursor(
                        &target.id,
                        next_rev,
                        Some(fp),
                        Some(digest),
                        synced_at,
                        None,
                        None,
                    )
                    .await?;
                Ok(SyncRunResult {
                    pulled_count: 0,
                    pushed_count: total_items,
                    conflict_count: 0,
                    latest_seq: next_rev,
                    synced_at,
                })
            }
            LocalDirGetResult::Ok {
                bundle: remote_bundle,
                fingerprint,
                merged_conflict_files,
            } => {
                let key_ok = vault
                    .verify_master_key_against(&remote_bundle.key_check)
                    .await?;
                if remote_bundle.kdf.salt != current_meta.kdf.salt || !key_ok {
                    return Err(
                        "本地同步目录中的加密备份盐值或主密码与本机不一致，已中止同步以保护数据安全"
                            .to_string(),
                    );
                }

                let merged = vault.merge_snapshot_envelopes(&remote_bundle.items).await?;
                let has_conflicts = !merged_conflict_files.is_empty();
                if !force_full && !needs_catchup && !merged.needs_push && !has_conflicts {
                    let synced_at = now_ms();
                    let digest = vault.compute_envelopes_digest().await?;
                    vault
                        .update_sync_target_cursor(
                            &target.id,
                            remote_bundle.revision,
                            Some(fingerprint),
                            Some(digest),
                            synced_at,
                            None,
                            None,
                        )
                        .await?;
                    return Ok(SyncRunResult {
                        pulled_count: merged.pulled_count,
                        pushed_count: 0,
                        conflict_count: merged.conflict_count,
                        latest_seq: remote_bundle.revision,
                        synced_at,
                    });
                }

                let next_rev = remote_bundle.revision.max(0) + 1;
                let snapshot = vault.build_snapshot_map_for_upload(next_rev).await?;
                let total_items = snapshot.items.len();
                let updated_bundle = WebDavVaultBundle {
                    format: "xiziterm-e2ee-webdav-v1".to_string(),
                    schema_version: SCHEMA_VERSION,
                    updated_at: now_ms(),
                    updated_by_device_id: current_meta.device_id,
                    revision: next_rev,
                    kdf: current_meta.kdf,
                    key_check: current_meta.key_check,
                    items: snapshot.items,
                };
                let new_fp = write_local_dir_vault_bundle(
                    &dir_path,
                    &updated_bundle,
                    &merged_conflict_files,
                )
                .await?;
                let synced_at = now_ms();
                let digest = vault.compute_envelopes_digest().await?;
                vault
                    .update_sync_target_cursor(
                        &target.id,
                        next_rev,
                        Some(new_fp),
                        Some(digest),
                        synced_at,
                        None,
                        None,
                    )
                    .await?;
                let pushed = if snapshot.pushed_count > 0 {
                    snapshot.pushed_count
                } else if force_full || needs_catchup {
                    total_items
                } else {
                    0
                };
                Ok(SyncRunResult {
                    pulled_count: merged.pulled_count,
                    pushed_count: pushed,
                    conflict_count: merged.conflict_count + merged_conflict_files.len(),
                    latest_seq: next_rev,
                    synced_at,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::HostInput;
    use crate::services::crypto::{encrypt_vault_item, EnvelopeMetaInput};

    #[tokio::test]
    async fn multi_target_two_local_dirs_converge_and_isolate_faults() {
        let root = std::env::temp_dir().join(format!("xiziterm_redundancy_{}", Uuid::new_v4()));
        let dir_a = root.join("drive_a");
        let dir_b = root.join("drive_b");
        tokio::fs::create_dir_all(&dir_a).await.unwrap();
        tokio::fs::create_dir_all(&dir_b).await.unwrap();

        let vault = VaultService::new_with_root(root.join("app_data"));
        let sync = SyncService::new();

        vault
            .initialize("master_pw_123".to_string(), Some("Redundant".to_string()))
            .await
            .unwrap();

        vault
            .save_host(HostInput {
                id: None,
                group_id: None,
                name: "Host-1".to_string(),
                hostname: "10.0.0.1".to_string(),
                port: 22,
                username: "root".to_string(),
                auth_type: "password".to_string(),
                password: Some("pw1".to_string()),
                private_key: None,
                passphrase: None,
                tags: vec![],
                notes: String::new(),
                keep_alive_interval: 30,
            })
            .await
            .unwrap();

        // Register 2 redundant local-dir sync targets
        let t_a = SyncTargetMeta {
            id: "t-a".to_string(),
            name: "Drive A".to_string(),
            enabled: true,
            provider: "local-dir".to_string(),
            server_url: dir_a.to_string_lossy().to_string(),
            username: "夸克网盘".to_string(),
            webdav_remote_dir: None,
            last_etag: None,
            gist_id: None,
            proxy_url: None,
            last_server_seq: 0,
            last_synced_digest: None,
            last_synced_at: None,
        };
        let t_b = SyncTargetMeta {
            id: "t-b".to_string(),
            name: "Drive B".to_string(),
            enabled: true,
            provider: "local-dir".to_string(),
            server_url: dir_b.to_string_lossy().to_string(),
            username: "OneDrive".to_string(),
            webdav_remote_dir: None,
            last_etag: None,
            gist_id: None,
            proxy_url: None,
            last_server_seq: 0,
            last_synced_digest: None,
            last_synced_at: None,
        };
        vault.upsert_sync_target(t_a).await.unwrap();
        vault.upsert_sync_target(t_b).await.unwrap();

        // Check account registry reports 2 redundant targets
        let vst = vault.get_status().await;
        assert_eq!(vst.accounts[0].sync_target_count, Some(2));

        // First multi-target sync pushes Host-1 to BOTH dir_a and dir_b
        let (_r1, warn1) = sync
            .run_multi_target_sync_core(&vault, None)
            .await
            .unwrap();
        assert!(warn1.is_none());

        let LocalDirGetResult::Ok {
            bundle: ba1,
            fingerprint: _fpa,
            ..
        } = read_local_dir_vault_bundle(&dir_a).await.unwrap()
        else {
            panic!("dir_a should have vault file");
        };
        let LocalDirGetResult::Ok {
            bundle: mut bb1, ..
        } = read_local_dir_vault_bundle(&dir_b).await.unwrap()
        else {
            panic!("dir_b should have vault file");
        };
        assert_eq!(ba1.items.len(), bb1.items.len());

        // Inject Host-2 externally into dir_b ONLY (simulating another PC syncing via OneDrive)
        let meta = vault.get_meta().await.unwrap();
        let derived = crate::services::crypto::derive_master_key(
            "master_pw_123".to_string(),
            meta.kdf.clone(),
        )
        .await
        .unwrap();
        let host2 = crate::models::HostConfig {
            id: "host-external-2".to_string(),
            group_id: None,
            name: "Host-2-From-DriveB".to_string(),
            hostname: "10.0.0.2".to_string(),
            port: 22,
            username: "admin".to_string(),
            auth_type: "password".to_string(),
            password: Some("pw2".to_string()),
            private_key: None,
            passphrase: None,
            tags: vec![],
            notes: String::new(),
            keep_alive_interval: 30,
            created_at: now_ms(),
            updated_at: now_ms(),
            deleted_at: None,
            sync_version: 1,
        };
        let env2 = encrypt_vault_item(
            &derived,
            "host",
            &host2.id,
            &host2,
            EnvelopeMetaInput {
                is_deleted: false,
                client_updated_at: host2.updated_at,
                dirty: Some(false),
                server_seq: Some(2),
            },
        )
        .unwrap();
        bb1.revision += 1;
        bb1.items.insert(host2.id.clone(), env2);
        write_local_dir_vault_bundle(&dir_b, &bb1, &[])
            .await
            .unwrap();

        // Run multi-target sync -> Pass 1 pulls Host-2 from dir_b, Pass 2 fans it out to dir_a!
        let (r2, warn2) = sync
            .run_multi_target_sync_core(&vault, None)
            .await
            .unwrap();
        assert!(warn2.is_none());
        assert!(r2.pulled_count >= 1);

        let active_hosts = vault.get_active_data().await.unwrap().hosts;
        assert!(active_hosts.iter().any(|h| h.name == "Host-1"));
        assert!(active_hosts.iter().any(|h| h.name == "Host-2-From-DriveB"));

        let LocalDirGetResult::Ok { bundle: ba2, .. } =
            read_local_dir_vault_bundle(&dir_a).await.unwrap()
        else {
            panic!("dir_a missing after convergence");
        };
        assert!(
            ba2.items.contains_key("host-external-2"),
            "dir_a must converge to contain Host-2 pulled from dir_b"
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
