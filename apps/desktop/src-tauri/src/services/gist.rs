use reqwest::{Client, Method, Proxy};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;

use crate::models::{SyncGistTestPayload, SyncGistTestResult, WebDavVaultBundle};
use crate::services::webdav::WEBDAV_VAULT_FILENAME;

const LEGACY_VAULT_FILENAME: &str = "nexusterm-vault.enc.json";
const GIST_DESCRIPTION: &str = "XiZiTerm Zero-Knowledge Encrypted Vault (DO NOT EDIT MANUALLY)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GistProviderKind {
    Gitee,
    Github,
}

impl GistProviderKind {
    pub fn from_str(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "gitee-gist" => Ok(Self::Gitee),
            "github-gist" => Ok(Self::Github),
            other => Err(format!("不支持的 Gist 同步平台: {other}")),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Gitee => "gitee-gist",
            Self::Github => "github-gist",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Gitee => "Gitee",
            Self::Github => "GitHub",
        }
    }

    fn base_api_url(&self) -> &'static str {
        match self {
            Self::Gitee => "https://gitee.com/api/v5",
            Self::Github => "https://api.github.com",
        }
    }
}

#[derive(Debug, Clone)]
pub struct GistConnectionConfig {
    pub provider: GistProviderKind,
    pub token: String,
    pub gist_id: Option<String>,
    pub proxy_url: Option<String>,
}

pub enum GistGetResult {
    NotFound {
        resolved_gist_id: Option<String>,
    },
    Ok {
        gist_id: String,
        gist_url: String,
        version_tag: Option<String>,
        bundle: WebDavVaultBundle,
    },
}

pub struct GistUpsertOutcome {
    pub gist_id: String,
    pub gist_url: String,
    pub version_tag: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct GistUserResponse {
    login: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct GistFileObject {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    raw_url: Option<String>,
    #[serde(default)]
    truncated: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
struct GistSummary {
    id: String,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    files: HashMap<String, GistFileObject>,
}

pub fn extract_gist_id(raw: Option<&str>) -> Option<String> {
    let input = raw?.trim();
    if input.is_empty() {
        return None;
    }

    let without_query = input
        .split('?')
        .next()
        .unwrap_or(input)
        .split('#')
        .next()
        .unwrap_or(input)
        .trim_end_matches('/');

    let candidate = if without_query.contains('/') {
        let seg = without_query.rsplit('/').next().unwrap_or("");
        seg.strip_suffix(".git").unwrap_or(seg)
    } else {
        without_query.strip_suffix(".git").unwrap_or(without_query)
    };

    if candidate.is_empty() {
        return None;
    }

    if candidate
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        Some(candidate.to_string())
    } else {
        None
    }
}

pub fn build_gist_http_client(
    default_client: &Client,
    proxy_url: Option<&str>,
) -> Result<Client, String> {
    let cleaned = proxy_url.map(str::trim).filter(|s| !s.is_empty());
    let Some(raw_proxy) = cleaned else {
        return Ok(default_client.clone());
    };

    let proxy = Proxy::all(raw_proxy).map_err(|e| {
        format!("代理地址格式无效（支持 http://、https://、socks5://）: {e}")
    })?;

    Client::builder()
        .user_agent(concat!("XiZiTerm/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(25))
        .proxy(proxy)
        .build()
        .map_err(|e| format!("初始化代理 HTTP 客户端失败: {e}"))
}

fn format_network_error(provider: GistProviderKind, has_proxy: bool, err: reqwest::Error) -> String {
    let base = if err.is_timeout() {
        format!("连接 {} API 超时", provider.display_name())
    } else {
        format!("请求 {} API 失败: {err}", provider.display_name())
    };
    if provider == GistProviderKind::Github && !has_proxy {
        format!("{base}（若当前网络直连 GitHub 受限，可填写本地 HTTP/SOCKS5 代理地址，或改用 Gitee 代码片段同步）")
    } else {
        base
    }
}

fn format_http_status_error(provider: GistProviderKind, status: u16, context: &str) -> String {
    let name = provider.display_name();
    match status {
        401 => format!("{name} 认证失败 (401)：请检查私人令牌 (PAT) 是否正确或已过期"),
        403 => match provider {
            GistProviderKind::Gitee => {
                "Gitee 权限不足 (403)：请确认生成的私人令牌已勾选 gists 权限".to_string()
            }
            GistProviderKind::Github => {
                "GitHub 权限不足或触发限流 (403)：请确认 Token 拥有 gist 读写权限".to_string()
            }
        },
        404 => format!("未找到指定的 {name} 代码片段 (404)：请检查 Gist ID 是否正确或是否属于当前账号（{context}）"),
        _ => format!("{name} API 请求失败 ({context})：HTTP {status}"),
    }
}

fn apply_auth_headers(
    req: reqwest::RequestBuilder,
    provider: GistProviderKind,
    token: &str,
) -> reqwest::RequestBuilder {
    match provider {
        GistProviderKind::Gitee => req
            .header("Authorization", format!("token {token}"))
            .header("Accept", "application/json"),
        GistProviderKind::Github => req
            .header("Authorization", format!("Bearer {token}"))
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28"),
    }
}

fn find_vault_file_entry(files: &HashMap<String, GistFileObject>) -> Option<&GistFileObject> {
    files
        .get(WEBDAV_VAULT_FILENAME)
        .or_else(|| files.get(LEGACY_VAULT_FILENAME))
}

fn select_vault_gist_from_list(gists: &[GistSummary]) -> Option<&GistSummary> {
    gists
        .iter()
        .filter(|g| find_vault_file_entry(&g.files).is_some())
        .max_by(|a, b| {
            let ta = a.updated_at.as_deref().unwrap_or("");
            let tb = b.updated_at.as_deref().unwrap_or("");
            ta.cmp(tb)
        })
}

async fn verify_user(
    client: &Client,
    config: &GistConnectionConfig,
    has_proxy: bool,
) -> Result<String, String> {
    let url = format!("{}/user", config.provider.base_api_url());
    let req = apply_auth_headers(
        client
            .request(Method::GET, &url)
            .timeout(Duration::from_secs(15)),
        config.provider,
        config.token.trim(),
    );

    let res = req
        .send()
        .await
        .map_err(|e| format_network_error(config.provider, has_proxy, e))?;
    let status = res.status().as_u16();
    if !res.status().is_success() {
        return Err(format_http_status_error(config.provider, status, "验证令牌"));
    }

    let user: GistUserResponse = res
        .json()
        .await
        .map_err(|e| format!("解析 {} 用户信息失败: {e}", config.provider.display_name()))?;
    user.login
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{} 返回的用户信息缺少 login 字段", config.provider.display_name()))
}

async fn list_gists(
    client: &Client,
    config: &GistConnectionConfig,
    has_proxy: bool,
) -> Result<Vec<GistSummary>, String> {
    let url = match config.provider {
        GistProviderKind::Gitee => {
            format!("{}/gists?page=1&per_page=50", config.provider.base_api_url())
        }
        GistProviderKind::Github => {
            format!("{}/gists?per_page=50", config.provider.base_api_url())
        }
    };

    let req = apply_auth_headers(
        client
            .request(Method::GET, &url)
            .timeout(Duration::from_secs(20)),
        config.provider,
        config.token.trim(),
    );
    let res = req
        .send()
        .await
        .map_err(|e| format_network_error(config.provider, has_proxy, e))?;
    let status = res.status().as_u16();
    if !res.status().is_success() {
        return Err(format_http_status_error(
            config.provider,
            status,
            "获取代码片段列表",
        ));
    }

    res.json::<Vec<GistSummary>>()
        .await
        .map_err(|e| format!("解析 {} 代码片段列表失败: {e}", config.provider.display_name()))
}

async fn get_single_gist(
    client: &Client,
    config: &GistConnectionConfig,
    gist_id: &str,
    has_proxy: bool,
) -> Result<Option<GistSummary>, String> {
    let url = format!("{}/gists/{gist_id}", config.provider.base_api_url());
    let req = apply_auth_headers(
        client
            .request(Method::GET, &url)
            .timeout(Duration::from_secs(20)),
        config.provider,
        config.token.trim(),
    );
    let res = req
        .send()
        .await
        .map_err(|e| format_network_error(config.provider, has_proxy, e))?;
    let status = res.status().as_u16();
    if status == 404 {
        return Ok(None);
    }
    if !res.status().is_success() {
        return Err(format_http_status_error(
            config.provider,
            status,
            "读取代码片段",
        ));
    }

    let gist = res
        .json::<GistSummary>()
        .await
        .map_err(|e| format!("解析 {} 代码片段详情失败: {e}", config.provider.display_name()))?;
    Ok(Some(gist))
}

async fn read_gist_file_content(
    client: &Client,
    config: &GistConnectionConfig,
    file: &GistFileObject,
    has_proxy: bool,
) -> Result<String, String> {
    let needs_raw = file.truncated == Some(true)
        || file
            .content
            .as_deref()
            .map(str::trim)
            .map(str::is_empty)
            .unwrap_or(true);

    if !needs_raw {
        return Ok(file.content.clone().unwrap_or_default());
    }

    let raw_url = file
        .raw_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Gist 文件内容被截断且缺少 raw_url 下载地址".to_string())?;

    let req = apply_auth_headers(
        client
            .request(Method::GET, raw_url)
            .timeout(Duration::from_secs(25)),
        config.provider,
        config.token.trim(),
    );
    let res = req
        .send()
        .await
        .map_err(|e| format_network_error(config.provider, has_proxy, e))?;
    let status = res.status().as_u16();
    if !res.status().is_success() {
        return Err(format_http_status_error(
            config.provider,
            status,
            "下载完整 Gist 内容",
        ));
    }

    res.text()
        .await
        .map_err(|e| format!("读取 Gist 文件正文失败: {e}"))
}

pub async fn test_gist_connection(
    default_client: &Client,
    payload: SyncGistTestPayload,
) -> Result<SyncGistTestResult, String> {
    let provider = GistProviderKind::from_str(&payload.provider)?;
    let token = payload.token.trim().to_string();
    if token.is_empty() {
        return Err(format!("请输入 {} 私人令牌 (PAT)", provider.display_name()));
    }
    let has_proxy = payload
        .proxy_url
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    let raw_gist = payload.gist_id.as_deref().map(str::trim).unwrap_or("");
    let explicit_id = if raw_gist.is_empty() {
        None
    } else {
        Some(extract_gist_id(Some(raw_gist)).ok_or_else(|| {
            "Gist ID 或链接格式不正确，请粘贴完整链接或纯 ID（留空则自动检索/新建）".to_string()
        })?)
    };

    let config = GistConnectionConfig {
        provider,
        token,
        gist_id: explicit_id.clone(),
        proxy_url: payload.proxy_url,
    };
    let client = build_gist_http_client(default_client, config.proxy_url.as_deref())?;
    let username = verify_user(&client, &config, has_proxy).await?;

    if let Some(id) = explicit_id {
        let Some(gist) = get_single_gist(&client, &config, &id, has_proxy).await? else {
            return Err(format_http_status_error(provider, 404, &id));
        };
        let has_vault = find_vault_file_entry(&gist.files).is_some();
        let msg = if has_vault {
            format!("连接成功（账号：{username}），已检测到加密保险库文件 ({id})")
        } else {
            format!("连接成功（账号：{username}），指定 Gist 尚未包含备份文件，首次同步时将自动写入")
        };
        return Ok(SyncGistTestResult {
            username,
            gist_id: Some(gist.id),
            gist_url: gist.html_url,
            has_vault_file: has_vault,
            updated_at: gist.updated_at,
            message: msg,
        });
    }

    let gists = list_gists(&client, &config, has_proxy).await?;
    if let Some(found) = select_vault_gist_from_list(&gists) {
        return Ok(SyncGistTestResult {
            username: username.clone(),
            gist_id: Some(found.id.clone()),
            gist_url: found.html_url.clone(),
            has_vault_file: true,
            updated_at: found.updated_at.clone(),
            message: format!(
                "连接成功（账号：{username}），已自动发现已有加密备份 Gist ({})",
                found.id
            ),
        });
    }

    Ok(SyncGistTestResult {
        username: username.clone(),
        gist_id: None,
        gist_url: None,
        has_vault_file: false,
        updated_at: None,
        message: format!(
            "连接成功（账号：{username}），未发现已有备份，首次同步时将自动创建私密 Gist"
        ),
    })
}

pub async fn fetch_gist_vault_bundle(
    default_client: &Client,
    config: &GistConnectionConfig,
) -> Result<GistGetResult, String> {
    let has_proxy = config
        .proxy_url
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    let client = build_gist_http_client(default_client, config.proxy_url.as_deref())?;

    let target_gist = if let Some(ref explicit_id) = config.gist_id {
        match get_single_gist(&client, config, explicit_id, has_proxy).await? {
            Some(g) => g,
            None => {
                return Ok(GistGetResult::NotFound {
                    resolved_gist_id: None,
                })
            }
        }
    } else {
        let gists = list_gists(&client, config, has_proxy).await?;
        let Some(summary) = select_vault_gist_from_list(&gists) else {
            return Ok(GistGetResult::NotFound {
                resolved_gist_id: None,
            });
        };
        match get_single_gist(&client, config, &summary.id, has_proxy).await? {
            Some(g) => g,
            None => {
                return Ok(GistGetResult::NotFound {
                    resolved_gist_id: None,
                })
            }
        }
    };

    let Some(file_entry) = find_vault_file_entry(&target_gist.files) else {
        return Ok(GistGetResult::NotFound {
            resolved_gist_id: Some(target_gist.id),
        });
    };

    let content = read_gist_file_content(&client, config, file_entry, has_proxy).await?;
    let bundle: WebDavVaultBundle = serde_json::from_str(&content)
        .map_err(|e| format!("解析 Gist 中的加密保险库文件失败: {e}"))?;

    let gist_url = target_gist.html_url.unwrap_or_else(|| match config.provider {
        GistProviderKind::Gitee => format!("https://gitee.com/gists/{}", target_gist.id),
        GistProviderKind::Github => format!("https://gist.github.com/{}", target_gist.id),
    });

    Ok(GistGetResult::Ok {
        gist_id: target_gist.id,
        gist_url,
        version_tag: target_gist.updated_at,
        bundle,
    })
}

pub async fn upsert_gist_vault_bundle(
    default_client: &Client,
    config: &GistConnectionConfig,
    bundle: &WebDavVaultBundle,
) -> Result<GistUpsertOutcome, String> {
    let has_proxy = config
        .proxy_url
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    let client = build_gist_http_client(default_client, config.proxy_url.as_deref())?;
    let content = serde_json::to_string_pretty(bundle)
        .map_err(|e| format!("序列化加密保险库快照失败: {e}"))?;

    let (method, url, body) = if let Some(ref existing_id) = config.gist_id {
        let payload = match config.provider {
            GistProviderKind::Gitee => serde_json::json!({
                "access_token": config.token.trim(),
                "description": GIST_DESCRIPTION,
                "files": {
                    WEBDAV_VAULT_FILENAME: { "content": content }
                }
            }),
            GistProviderKind::Github => serde_json::json!({
                "description": GIST_DESCRIPTION,
                "files": {
                    WEBDAV_VAULT_FILENAME: { "content": content }
                }
            }),
        };
        (
            Method::PATCH,
            format!("{}/gists/{existing_id}", config.provider.base_api_url()),
            payload,
        )
    } else {
        let payload = match config.provider {
            GistProviderKind::Gitee => serde_json::json!({
                "access_token": config.token.trim(),
                "description": GIST_DESCRIPTION,
                "public": false,
                "files": {
                    WEBDAV_VAULT_FILENAME: { "content": content }
                }
            }),
            GistProviderKind::Github => serde_json::json!({
                "description": GIST_DESCRIPTION,
                "public": false,
                "files": {
                    WEBDAV_VAULT_FILENAME: { "content": content }
                }
            }),
        };
        (
            Method::POST,
            format!("{}/gists", config.provider.base_api_url()),
            payload,
        )
    };

    let req = apply_auth_headers(
        client
            .request(method, &url)
            .timeout(Duration::from_secs(30))
            .json(&body),
        config.provider,
        config.token.trim(),
    );

    let res = req
        .send()
        .await
        .map_err(|e| format_network_error(config.provider, has_proxy, e))?;
    let status = res.status().as_u16();
    if !res.status().is_success() {
        return Err(format_http_status_error(
            config.provider,
            status,
            if config.gist_id.is_some() {
                "更新代码片段"
            } else {
                "创建私密代码片段"
            },
        ));
    }

    let saved: GistSummary = res
        .json()
        .await
        .map_err(|e| format!("解析 {} 保存响应失败: {e}", config.provider.display_name()))?;
    let gist_url = saved.html_url.unwrap_or_else(|| match config.provider {
        GistProviderKind::Gitee => format!("https://gitee.com/gists/{}", saved.id),
        GistProviderKind::Github => format!("https://gist.github.com/{}", saved.id),
    });

    Ok(GistUpsertOutcome {
        gist_id: saved.id,
        gist_url,
        version_tag: saved.updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_gist_id_supports_urls_bare_ids_and_rejects_invalid() {
        assert_eq!(extract_gist_id(None), None);
        assert_eq!(extract_gist_id(Some("   ")), None);
        assert_eq!(
            extract_gist_id(Some("abcdef123456")),
            Some("abcdef123456".to_string())
        );
        assert_eq!(
            extract_gist_id(Some("https://gist.github.com/zcc0030/0123456789abcdef/")),
            Some("0123456789abcdef".to_string())
        );
        assert_eq!(
            extract_gist_id(Some("https://gist.github.com/zcc0030/0123456789abcdef.git?foo=1")),
            Some("0123456789abcdef".to_string())
        );
        assert_eq!(
            extract_gist_id(Some("https://gitee.com/zcc0030/codes/xyz_789-abc")),
            Some("xyz_789-abc".to_string())
        );
        assert_eq!(extract_gist_id(Some("bad id with spaces")), None);
    }

    #[test]
    fn select_vault_gist_picks_latest_matching_vault_file() {
        let mut f_other = HashMap::new();
        f_other.insert(
            "notes.txt".to_string(),
            GistFileObject {
                content: Some("hi".to_string()),
                raw_url: None,
                truncated: Some(false),
            },
        );
        let mut f_vault = HashMap::new();
        f_vault.insert(
            WEBDAV_VAULT_FILENAME.to_string(),
            GistFileObject {
                content: Some("{}".to_string()),
                raw_url: None,
                truncated: Some(false),
            },
        );

        let gists = vec![
            GistSummary {
                id: "other".to_string(),
                html_url: None,
                updated_at: Some("2026-12-31T10:00:00Z".to_string()),
                files: f_other,
            },
            GistSummary {
                id: "older".to_string(),
                html_url: None,
                updated_at: Some("2026-12-01T10:00:00Z".to_string()),
                files: f_vault.clone(),
            },
            GistSummary {
                id: "latest".to_string(),
                html_url: None,
                updated_at: Some("2026-12-30T10:00:00Z".to_string()),
                files: f_vault,
            },
        ];

        assert_eq!(
            select_vault_gist_from_list(&gists).map(|g| g.id.as_str()),
            Some("latest")
        );
    }
}
