use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use uuid::Uuid;

use crate::models::{DetectedCloudFolder, SyncLocalDirTestResult, WebDavVaultBundle};
use crate::services::webdav::WEBDAV_VAULT_FILENAME;

const LEGACY_VAULT_FILENAME: &str = "nexusterm-vault.enc.json";

pub enum LocalDirGetResult {
    NotFound,
    Ok {
        bundle: WebDavVaultBundle,
        fingerprint: String,
        merged_conflict_files: Vec<PathBuf>,
    },
}

pub fn infer_cloud_drive_label(path: &Path) -> String {
    let lower = path.to_string_lossy().to_lowercase();
    if lower.contains("quark") || lower.contains("夸克") {
        "夸克网盘".to_string()
    } else if lower.contains("baidu") || lower.contains("百度") {
        "百度网盘".to_string()
    } else if lower.contains("aliyun") || lower.contains("alipan") || lower.contains("阿里") {
        "阿里云盘".to_string()
    } else if lower.contains("onedrive") {
        "OneDrive".to_string()
    } else if lower.contains("com~apple~clouddocs") || lower.contains("icloud") {
        "iCloud Drive".to_string()
    } else if lower.contains("nutstore") || lower.contains("坚果云") {
        "坚果云".to_string()
    } else if lower.contains("dropbox") {
        "Dropbox".to_string()
    } else if lower.contains("google drive") || lower.contains("googledrive") {
        "Google Drive".to_string()
    } else if lower.contains("syncthing") {
        "Syncthing".to_string()
    } else {
        "本地同步目录".to_string()
    }
}

pub fn detect_local_cloud_folders() -> Vec<DetectedCloudFolder> {
    let mut candidates: Vec<(String, PathBuf)> = Vec::new();

    for env_key in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Ok(val) = std::env::var(env_key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                candidates.push(("onedrive".to_string(), PathBuf::from(trimmed)));
            }
        }
    }

    if let Some(home) = dirs::home_dir() {
        let subdirs = [
            ("onedrive", "OneDrive"),
            ("icloud", "Library/Mobile Documents/com~apple~CloudDocs"),
            ("nutstore", "Nutstore Files"),
            ("nutstore", "坚果云"),
            ("baidu", "百度网盘同步空间"),
            ("baidu", "BaiduNetdiskWorkspace"),
            ("quark", "夸克网盘"),
            ("quark", "QuarkPan"),
            ("aliyun", "阿里云盘"),
            ("dropbox", "Dropbox"),
            ("gdrive", "Google Drive"),
        ];
        for (id, rel) in subdirs {
            candidates.push((id.to_string(), home.join(rel)));
        }
    }

    let mut seen = HashSet::new();
    let mut results = Vec::new();

    for (id, root_path) in candidates {
        if !root_path.is_dir() {
            continue;
        }
        let suggested = root_path.join("XiZiTerm");
        let dedup_key = suggested.to_string_lossy().to_lowercase();
        if !seen.insert(dedup_key) {
            continue;
        }
        let has_existing_vault = suggested.join(WEBDAV_VAULT_FILENAME).is_file()
            || suggested.join(LEGACY_VAULT_FILENAME).is_file()
            || root_path.join(WEBDAV_VAULT_FILENAME).is_file();

        let label = infer_cloud_drive_label(&root_path);
        results.push(DetectedCloudFolder {
            id: format!("{id}-{}", results.len()),
            label,
            suggested_path: suggested.to_string_lossy().to_string(),
            has_existing_vault,
        });
        if results.len() >= 8 {
            break;
        }
    }

    results
}

fn find_canonical_vault_file(sync_dir: &Path) -> Option<PathBuf> {
    let primary = sync_dir.join(WEBDAV_VAULT_FILENAME);
    if primary.is_file() {
        return Some(primary);
    }
    let legacy = sync_dir.join(LEGACY_VAULT_FILENAME);
    if legacy.is_file() {
        return Some(legacy);
    }
    None
}

fn list_conflict_sibling_files(sync_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(sync_dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = name.to_lowercase();
        if lower == WEBDAV_VAULT_FILENAME
            || lower == LEGACY_VAULT_FILENAME
            || lower.contains(".tmp.")
            || !lower.ends_with(".json")
        {
            continue;
        }
        if lower.starts_with("xiziterm-vault") || lower.starts_with("nexusterm-vault") {
            out.push(path);
        }
    }
    out
}

fn file_mtime_ms(meta: &std::fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn compute_local_dir_disk_fingerprint(sync_dir: &Path) -> Option<String> {
    let canonical = find_canonical_vault_file(sync_dir)?;
    let meta = std::fs::metadata(&canonical).ok()?;
    let conflicts = list_conflict_sibling_files(sync_dir).len();
    Some(format!("{}:{}:{conflicts}", meta.len(), file_mtime_ms(&meta)))
}

async fn probe_dir_writable(dir: &Path) -> Result<(), String> {
    let probe = dir.join(format!(".xiziterm-write-check.{}.tmp", Uuid::new_v4()));
    tokio::fs::write(&probe, b"ok")
        .await
        .map_err(|e| format!("目录不可写（请检查文件夹权限）: {e}"))?;
    let _ = tokio::fs::remove_file(&probe).await;
    Ok(())
}

pub async fn test_local_sync_dir(raw_dir: &str) -> Result<SyncLocalDirTestResult, String> {
    let trimmed = raw_dir.trim();
    if trimmed.is_empty() {
        return Err("请输入或选择本地云盘同步目录路径".to_string());
    }
    let dir = PathBuf::from(trimmed);
    let label = infer_cloud_drive_label(&dir);

    if dir.exists() && !dir.is_dir() {
        return Err("所选路径是一个文件而非文件夹，请选择同步目录".to_string());
    }

    if dir.is_dir() {
        let writable = probe_dir_writable(&dir).await.is_ok();
        let has_vault_file = find_canonical_vault_file(&dir).is_some();
        let conflict_file_count = list_conflict_sibling_files(&dir).len();
        let message = if !writable {
            "目录存在但没有写入权限，请选择其他可写目录".to_string()
        } else if has_vault_file && conflict_file_count > 0 {
            format!(
                "已检测到现有加密备份与 {conflict_file_count} 个网盘冲突副本，同步时将自动无损合并"
            )
        } else if has_vault_file {
            format!("目录可写，已检测到现有加密备份文件 ({WEBDAV_VAULT_FILENAME})")
        } else {
            "目录可写，绑定后将在此自动创建零知识加密备份文件".to_string()
        };

        return Ok(SyncLocalDirTestResult {
            normalized_path: dir.to_string_lossy().to_string(),
            dir_exists: true,
            writable,
            has_vault_file,
            conflict_file_count,
            detected_provider_label: label,
            message,
        });
    }

    // Check closest existing ancestor for writability without leaving empty folders on test
    let mut ancestor = dir.parent();
    while let Some(anc) = ancestor {
        if anc.is_dir() {
            let writable = probe_dir_writable(anc).await.is_ok();
            let message = if writable {
                "该子目录尚不存在，绑定同步时将自动创建（父目录可写）".to_string()
            } else {
                "父目录没有写入权限，无法自动创建同步目录".to_string()
            };
            return Ok(SyncLocalDirTestResult {
                normalized_path: dir.to_string_lossy().to_string(),
                dir_exists: false,
                writable,
                has_vault_file: false,
                conflict_file_count: 0,
                detected_provider_label: label,
                message,
            });
        }
        ancestor = anc.parent();
    }

    Err("路径所在的磁盘或父目录不存在，请检查路径是否正确".to_string())
}

pub async fn read_local_dir_vault_bundle(sync_dir: &Path) -> Result<LocalDirGetResult, String> {
    if !sync_dir.exists() {
        return Ok(LocalDirGetResult::NotFound);
    }

    let Some(canonical_path) = find_canonical_vault_file(sync_dir) else {
        return Ok(LocalDirGetResult::NotFound);
    };

    let raw = tokio::fs::read_to_string(&canonical_path)
        .await
        .map_err(|e| format!("读取本地同步备份文件失败: {e}"))?;
    let mut bundle: WebDavVaultBundle = serde_json::from_str(&raw)
        .map_err(|e| format!("解析本地同步备份文件失败: {e}"))?;

    let conflict_paths = list_conflict_sibling_files(sync_dir);
    let mut merged_conflict_files = Vec::new();

    for cpath in conflict_paths {
        let Ok(c_raw) = tokio::fs::read_to_string(&cpath).await else {
            continue;
        };
        let Ok(c_bundle) = serde_json::from_str::<WebDavVaultBundle>(&c_raw) else {
            continue;
        };
        if c_bundle.kdf.salt != bundle.kdf.salt {
            continue;
        }
        for (item_id, env) in c_bundle.items {
            let should_take = bundle
                .items
                .get(&item_id)
                .map(|cur| env.client_updated_at > cur.client_updated_at)
                .unwrap_or(true);
            if should_take {
                bundle.items.insert(item_id, env);
            }
        }
        bundle.revision = bundle.revision.max(c_bundle.revision);
        merged_conflict_files.push(cpath);
    }

    let meta = std::fs::metadata(&canonical_path)
        .map_err(|e| format!("读取同步文件元数据失败: {e}"))?;
    let fingerprint = format!(
        "{}:{}:{}",
        meta.len(),
        file_mtime_ms(&meta),
        merged_conflict_files.len()
    );

    Ok(LocalDirGetResult::Ok {
        bundle,
        fingerprint,
        merged_conflict_files,
    })
}

pub async fn write_local_dir_vault_bundle(
    sync_dir: &Path,
    bundle: &WebDavVaultBundle,
    cleanup_conflicts: &[PathBuf],
) -> Result<String, String> {
    tokio::fs::create_dir_all(sync_dir)
        .await
        .map_err(|e| format!("创建本地同步目录失败: {e}"))?;

    let target_path = sync_dir.join(WEBDAV_VAULT_FILENAME);
    let tmp_path = sync_dir.join(format!(".xiziterm-vault.tmp.{}.json", Uuid::new_v4()));
    let json = serde_json::to_vec_pretty(bundle)
        .map_err(|e| format!("序列化加密保险库快照失败: {e}"))?;

    tokio::fs::write(&tmp_path, &json)
        .await
        .map_err(|e| format!("写入临时同步文件失败: {e}"))?;

    let mut replaced = false;
    for _ in 0..3 {
        if tokio::fs::rename(&tmp_path, &target_path).await.is_ok() {
            replaced = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    if !replaced {
        if let Err(e) = tokio::fs::copy(&tmp_path, &target_path).await {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(format!("更新本地同步文件失败（可能正被网盘客户端占用）: {e}"));
        }
        let _ = tokio::fs::remove_file(&tmp_path).await;
    }

    for conflict_path in cleanup_conflicts {
        let _ = tokio::fs::remove_file(conflict_path).await;
    }

    let meta = std::fs::metadata(&target_path)
        .map_err(|e| format!("读取已写入同步文件元数据失败: {e}"))?;
    Ok(format!("{}:{}:0", meta.len(), file_mtime_ms(&meta)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CipherPayload, EncryptedEnvelope, KdfParams};
    use std::collections::HashMap;

    fn make_bundle(revision: i64, salt: &str, items: HashMap<String, EncryptedEnvelope>) -> WebDavVaultBundle {
        WebDavVaultBundle {
            format: "xiziterm-e2ee-webdav-v1".to_string(),
            schema_version: 1,
            updated_at: revision * 1000,
            updated_by_device_id: "dev-1".to_string(),
            revision,
            kdf: KdfParams {
                algorithm: "pbkdf2-sha512".to_string(),
                iterations: 600_000,
                key_length: 32,
                salt: salt.to_string(),
            },
            key_check: CipherPayload {
                iv: "aXY=".to_string(),
                auth_tag: "dGFn".to_string(),
                ciphertext: "Y2lwaGVy".to_string(),
            },
            items,
        }
    }

    fn make_env(id: &str, updated_at: i64) -> EncryptedEnvelope {
        EncryptedEnvelope {
            item_id: id.to_string(),
            item_type: "host".to_string(),
            schema_version: 1,
            iv: "aXY=".to_string(),
            auth_tag: "dGFn".to_string(),
            ciphertext: format!("cipher-{updated_at}"),
            is_deleted: false,
            client_updated_at: updated_at,
            server_seq: Some(1),
            dirty: Some(false),
        }
    }

    #[test]
    fn infer_cloud_drive_label_recognizes_common_providers() {
        assert_eq!(infer_cloud_drive_label(Path::new(r"D:\夸克网盘\XiZiTerm")), "夸克网盘");
        assert_eq!(infer_cloud_drive_label(Path::new(r"D:\BaiduNetdiskWorkspace\XiZiTerm")), "百度网盘");
        assert_eq!(infer_cloud_drive_label(Path::new(r"C:\Users\zcc\OneDrive\XiZiTerm")), "OneDrive");
        assert_eq!(infer_cloud_drive_label(Path::new("/Users/zcc/Library/Mobile Documents/com~apple~CloudDocs/XiZiTerm")), "iCloud Drive");
        assert_eq!(infer_cloud_drive_label(Path::new(r"E:\CustomFolder\XiZiTerm")), "本地同步目录");
    }

    #[tokio::test]
    async fn local_dir_merges_conflict_copy_and_cleans_up() {
        let dir = std::env::temp_dir().join(format!("xiziterm_local_sync_{}", Uuid::new_v4()));
        tokio::fs::create_dir_all(&dir).await.unwrap();

        let mut base_items = HashMap::new();
        base_items.insert("h1".to_string(), make_env("h1", 100));
        let base_bundle = make_bundle(2, "same-salt", base_items);
        let fp1 = write_local_dir_vault_bundle(&dir, &base_bundle, &[]).await.unwrap();
        assert!(!fp1.is_empty());

        // Simulate cloud drive creating a conflict copy with newer h1 and new h2
        let mut conflict_items = HashMap::new();
        conflict_items.insert("h1".to_string(), make_env("h1", 250));
        conflict_items.insert("h2".to_string(), make_env("h2", 200));
        let conflict_bundle = make_bundle(3, "same-salt", conflict_items);
        let conflict_path = dir.join("xiziterm-vault.enc (conflict-copy).json");
        tokio::fs::write(
            &conflict_path,
            serde_json::to_vec_pretty(&conflict_bundle).unwrap(),
        )
        .await
        .unwrap();

        let LocalDirGetResult::Ok {
            bundle: merged,
            merged_conflict_files,
            ..
        } = read_local_dir_vault_bundle(&dir).await.unwrap()
        else {
            panic!("expected Ok bundle");
        };

        assert_eq!(merged_conflict_files.len(), 1);
        assert_eq!(merged.revision, 3);
        assert_eq!(merged.items.get("h1").unwrap().client_updated_at, 250);
        assert!(merged.items.contains_key("h2"));

        write_local_dir_vault_bundle(&dir, &merged, &merged_conflict_files)
            .await
            .unwrap();
        assert!(!conflict_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
