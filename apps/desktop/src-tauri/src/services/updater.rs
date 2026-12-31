use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::models::{
    AppRuntimeInfo, AppUpdateCheckResult, AppUpdateProgressEvent, IPC_EVENT_APP_UPDATE_PROGRESS,
};

pub const APP_NAME: &str = "XiZiTerm";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO_URL: &str = "https://github.com/zcc0030/XiZiTerm";
pub const GITHUB_RELEASES_URL: &str = "https://github.com/zcc0030/XiZiTerm/releases";
const GITHUB_LATEST_API_URL: &str = "https://api.github.com/repos/zcc0030/XiZiTerm/releases/latest";

#[cfg(target_os = "windows")]
const WIN_CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(target_os = "windows")]
const WIN_CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

#[derive(Debug, Clone)]
pub struct InstallProbe {
    pub os: String,
    pub is_debug: bool,
    pub exe_path: String,
    pub has_scoop_markers: bool,
    pub has_homebrew_caskroom: bool,
    pub homebrew_bin: Option<String>,
    pub appimage_env: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedChannel {
    pub channel: String,
    pub label: String,
    pub update_strategy: String,
    pub package_manager_command: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GithubReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubLatestRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    pub html_url: String,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub assets: Vec<GithubReleaseAsset>,
}

pub enum PreparedUpdate {
    #[cfg(target_os = "windows")]
    WindowsPowerShellScript { script_path: PathBuf },
    #[cfg(not(target_os = "windows"))]
    UnixShellScript { script_path: PathBuf },
}

#[derive(Clone)]
pub struct UpdaterService {
    http: reqwest::Client,
    last_check: Arc<Mutex<Option<AppUpdateCheckResult>>>,
    installing: Arc<AtomicBool>,
}

impl UpdaterService {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .user_agent(format!("{APP_NAME}/{APP_VERSION}"))
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(300))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            http,
            last_check: Arc::new(Mutex::new(None)),
            installing: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn get_runtime_info(&self) -> AppRuntimeInfo {
        let probe = detect_install_probe();
        let detected = classify_install_channel(&probe);
        let display_exe = probe
            .appimage_env
            .clone()
            .unwrap_or_else(|| probe.exe_path.clone());

        AppRuntimeInfo {
            app_name: APP_NAME.to_string(),
            version: APP_VERSION.to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            install_channel: detected.channel,
            install_channel_label: detected.label,
            exe_path: display_exe,
            repo_url: GITHUB_REPO_URL.to_string(),
            releases_url: GITHUB_RELEASES_URL.to_string(),
            package_manager_command: detected.package_manager_command,
        }
    }

    pub async fn check_update(&self) -> Result<AppUpdateCheckResult, String> {
        let probe = detect_install_probe();
        let detected = classify_install_channel(&probe);

        let resp = self
            .http
            .get(GITHUB_LATEST_API_URL)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format!("连接 GitHub Releases 接口失败: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            let detail = body.chars().take(180).collect::<String>();
            return Err(format!(
                "查询最新版本失败 (HTTP {}): {}",
                status.as_u16(),
                if detail.trim().is_empty() {
                    "请稍后重试或检查网络代理设置".to_string()
                } else {
                    detail
                }
            ));
        }

        let release: GithubLatestRelease = resp
            .json()
            .await
            .map_err(|e| format!("解析 GitHub 版本响应失败: {e}"))?;

        let latest_version = strip_v_prefix(&release.tag_name);
        if latest_version.is_empty() {
            return Err("远端 Release 未包含有效版本号标签".to_string());
        }

        let has_update = is_newer_version(APP_VERSION, &latest_version);
        let matched_asset = select_release_asset(
            &release.assets,
            std::env::consts::OS,
            std::env::consts::ARCH,
            &detected.channel,
        );

        let asset_sha256 = matched_asset.and_then(|a| parse_sha256_digest(a.digest.as_deref()));

        let release_title = release
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("XiZiTerm v{latest_version}"));

        let result = AppUpdateCheckResult {
            current_version: APP_VERSION.to_string(),
            latest_version,
            has_update,
            install_channel: detected.channel,
            install_channel_label: detected.label,
            update_strategy: detected.update_strategy,
            package_manager_command: detected.package_manager_command,
            release_title,
            release_notes: release.body.unwrap_or_default(),
            release_url: release.html_url,
            published_at: release.published_at,
            asset_name: matched_asset.map(|a| a.name.clone()),
            asset_download_url: matched_asset.map(|a| a.browser_download_url.clone()),
            asset_size: matched_asset.map(|a| a.size),
            asset_sha256,
        };

        *self.last_check.lock().await = Some(result.clone());
        Ok(result)
    }

    pub async fn prepare_update(&self, app: &AppHandle) -> Result<PreparedUpdate, String> {
        if self
            .installing
            .compare_exchange(false, true, AtomicOrdering::SeqCst, AtomicOrdering::SeqCst)
            .is_err()
        {
            return Err("已有升级任务正在执行中，请勿重复操作".to_string());
        }

        let res = self.prepare_update_inner(app).await;
        if let Err(ref err) = res {
            self.installing.store(false, AtomicOrdering::SeqCst);
            emit_progress(
                app,
                "error",
                format!("升级中止：{err}"),
                None,
                None,
                None,
            );
        }
        res
    }

    async fn prepare_update_inner(&self, app: &AppHandle) -> Result<PreparedUpdate, String> {
        emit_progress(app, "checking", "正在核对最新版本与安装渠道信息...", None, None, None);

        let cached = self.last_check.lock().await.clone();
        let check = match cached {
            Some(c) if c.has_update => c,
            _ => self.check_update().await?,
        };

        if !check.has_update {
            return Err(format!(
                "当前版本 v{} 已是最新版本，无需升级",
                check.current_version
            ));
        }

        let probe = detect_install_probe();

        match check.install_channel.as_str() {
            "dev" => Err(
                "当前处于本地开发调试模式 (cargo/tauri dev)，请通过 git pull 重新编译或前往发行页下载正式版"
                    .to_string(),
            ),
            "scoop" => self.prepare_scoop_update(app, &probe).await,
            "homebrew" => self.prepare_homebrew_update(app, &probe).await,
            "github-portable" | "github-macos-app" | "github-appimage" | "github-deb" => {
                self.prepare_github_direct_update(app, &probe, &check).await
            }
            other => Err(format!("暂不支持该安装渠道的自动升级: {other}")),
        }
    }

    #[cfg(target_os = "windows")]
    async fn prepare_scoop_update(
        &self,
        app: &AppHandle,
        probe: &InstallProbe,
    ) -> Result<PreparedUpdate, String> {
        emit_progress(
            app,
            "syncing-pm",
            "检测到 Scoop 安装渠道，正在同步 Scoop 软件源仓库 (scoop update)...",
            None,
            None,
            Some(25.0),
        );

        let current_exe = PathBuf::from(&probe.exe_path);
        let (scoop_ps1, relaunch_exe) = resolve_scoop_paths(&current_exe);

        let sync_script = if let Some(ref ps1) = scoop_ps1 {
            format!("& '{}' update", escape_ps_single_quoted(&ps1.to_string_lossy()))
        } else {
            "& scoop update".to_string()
        };

        let output = tokio::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &sync_script,
            ])
            .creation_flags(WIN_CREATE_NO_WINDOW)
            .output()
            .await
            .map_err(|e| format!("调用 Scoop 失败: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let detail = if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else {
                stdout.trim().to_string()
            };
            return Err(format!(
                "Scoop 仓库同步失败: {}",
                if detail.is_empty() {
                    "请检查网络或手动执行 scoop update xiziterm".to_string()
                } else {
                    detail
                }
            ));
        }

        emit_progress(
            app,
            "syncing-pm",
            "Scoop 软件源同步完成，正在准备后台自动升级与重启脚本...",
            None,
            None,
            Some(85.0),
        );

        let target_pid = std::process::id();
        let scoop_ps1_str = scoop_ps1
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let relaunch_str = relaunch_exe.to_string_lossy().to_string();
        let fallback_str = current_exe.to_string_lossy().to_string();

        let ps_content = format!(
            "\u{FEFF}$ErrorActionPreference = 'Continue'\r\n\
$TargetPid = {target_pid}\r\n\
$ScoopPs1 = '{scoop_ps1}'\r\n\
$RelaunchExe = '{relaunch}'\r\n\
$FallbackExe = '{fallback}'\r\n\
$LogFile = Join-Path $env:TEMP 'xiziterm-updater.log'\r\n\
\"[$(Get-Date -Format o)] Scoop updater waiting for PID $TargetPid...\" | Out-File -FilePath $LogFile -Encoding utf8\r\n\
try {{ Wait-Process -Id $TargetPid -Timeout 20 -ErrorAction SilentlyContinue }} catch {{}}\r\n\
Start-Sleep -Milliseconds 450\r\n\
\"[$(Get-Date -Format o)] Executing scoop update xiziterm...\" | Out-File -FilePath $LogFile -Append -Encoding utf8\r\n\
if ($ScoopPs1 -and (Test-Path -LiteralPath $ScoopPs1)) {{\r\n\
  & $ScoopPs1 update xiziterm *>> $LogFile\r\n\
}} elseif (Get-Command scoop -ErrorAction SilentlyContinue) {{\r\n\
  & scoop update xiziterm *>> $LogFile\r\n\
}}\r\n\
Start-Sleep -Milliseconds 300\r\n\
if (Test-Path -LiteralPath $RelaunchExe) {{\r\n\
  Start-Process -FilePath $RelaunchExe -WorkingDirectory (Split-Path -Parent $RelaunchExe)\r\n\
}} elseif (Test-Path -LiteralPath $FallbackExe) {{\r\n\
  Start-Process -FilePath $FallbackExe -WorkingDirectory (Split-Path -Parent $FallbackExe)\r\n\
}}\r\n\
Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue\r\n",
            scoop_ps1 = escape_ps_single_quoted(&scoop_ps1_str),
            relaunch = escape_ps_single_quoted(&relaunch_str),
            fallback = escape_ps_single_quoted(&fallback_str),
        );

        let script_path =
            std::env::temp_dir().join(format!("xiziterm-scoop-upgrade-{}.ps1", Uuid::new_v4()));
        tokio::fs::write(&script_path, ps_content.as_bytes())
            .await
            .map_err(|e| format!("写入 Scoop 升级辅助脚本失败: {e}"))?;

        Ok(PreparedUpdate::WindowsPowerShellScript { script_path })
    }

    #[cfg(not(target_os = "windows"))]
    async fn prepare_scoop_update(
        &self,
        _app: &AppHandle,
        _probe: &InstallProbe,
    ) -> Result<PreparedUpdate, String> {
        Err("Scoop 升级仅支持 Windows 平台".to_string())
    }

    #[cfg(not(target_os = "windows"))]
    async fn prepare_homebrew_update(
        &self,
        app: &AppHandle,
        probe: &InstallProbe,
    ) -> Result<PreparedUpdate, String> {
        let brew_bin = probe
            .homebrew_bin
            .clone()
            .ok_or_else(|| "未检测到 Homebrew 可执行文件 (brew)".to_string())?;

        emit_progress(
            app,
            "syncing-pm",
            "检测到 Homebrew Cask 安装渠道，正在同步 Homebrew 软件源 (brew update)...",
            None,
            None,
            Some(25.0),
        );

        let output = tokio::process::Command::new(&brew_bin)
            .arg("update")
            .env("HOMEBREW_NO_INSTALL_CLEANUP", "1")
            .output()
            .await
            .map_err(|e| format!("调用 Homebrew 失败: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "Homebrew 软件源同步失败: {}",
                stderr.trim()
            ));
        }

        emit_progress(
            app,
            "syncing-pm",
            "Homebrew 软件源同步完成，正在准备后台自动升级与重启脚本...",
            None,
            None,
            Some(85.0),
        );

        let app_bundle = resolve_macos_app_bundle(Path::new(&probe.exe_path))
            .unwrap_or_else(|| PathBuf::from("/Applications/XiZiTerm.app"));
        let target_pid = std::process::id();

        let sh_content = format!(
            "#!/bin/sh\n\
LOG=\"/tmp/xiziterm-updater.log\"\n\
echo \"[$(date)] Waiting for XiZiTerm PID {target_pid}...\" > \"$LOG\"\n\
i=0\n\
while kill -0 {target_pid} 2>/dev/null && [ $i -lt 60 ]; do\n\
  sleep 0.3\n\
  i=$((i + 1))\n\
done\n\
sleep 0.4\n\
HOMEBREW_NO_AUTO_UPDATE=1 {} upgrade --cask xiziterm >> \"$LOG\" 2>&1 || {} reinstall --cask xiziterm >> \"$LOG\" 2>&1\n\
/usr/bin/xattr -cr {} 2>/dev/null || true\n\
/usr/bin/codesign --force --deep --sign - {} 2>/dev/null || true\n\
/usr/bin/open {}\n\
rm -f \"$0\"\n",
            escape_sh_single_quoted(&brew_bin),
            escape_sh_single_quoted(&brew_bin),
            escape_sh_single_quoted(&app_bundle.to_string_lossy()),
            escape_sh_single_quoted(&app_bundle.to_string_lossy()),
            escape_sh_single_quoted(&app_bundle.to_string_lossy()),
        );

        let script_path =
            std::env::temp_dir().join(format!("xiziterm-brew-upgrade-{}.sh", Uuid::new_v4()));
        write_executable_shell_script(&script_path, &sh_content).await?;

        Ok(PreparedUpdate::UnixShellScript { script_path })
    }

    #[cfg(target_os = "windows")]
    async fn prepare_homebrew_update(
        &self,
        _app: &AppHandle,
        _probe: &InstallProbe,
    ) -> Result<PreparedUpdate, String> {
        Err("Homebrew 升级仅支持 macOS 平台".to_string())
    }

    async fn prepare_github_direct_update(
        &self,
        app: &AppHandle,
        probe: &InstallProbe,
        check: &AppUpdateCheckResult,
    ) -> Result<PreparedUpdate, String> {
        let download_url = check
            .asset_download_url
            .as_deref()
            .ok_or_else(|| "未在 GitHub 最新 Release 中找到匹配当前系统架构的安装包".to_string())?;
        let asset_name = check
            .asset_name
            .as_deref()
            .unwrap_or("XiZiTerm-update.pkg");

        let staging_dir =
            std::env::temp_dir().join(format!("xiziterm-update-{}", Uuid::new_v4()));
        tokio::fs::create_dir_all(&staging_dir)
            .await
            .map_err(|e| format!("创建临时升级目录失败: {e}"))?;

        let archive_path = staging_dir.join(asset_name);

        if let Err(e) = self
            .download_and_verify_asset(
                app,
                download_url,
                asset_name,
                check.asset_size,
                check.asset_sha256.as_deref(),
                &archive_path,
            )
            .await
        {
            let _ = tokio::fs::remove_dir_all(&staging_dir).await;
            return Err(e);
        }

        let staged_res = self
            .stage_extracted_update(app, probe, &staging_dir, &archive_path, &check.install_channel)
            .await;

        if staged_res.is_err() {
            let _ = tokio::fs::remove_dir_all(&staging_dir).await;
        }
        staged_res
    }

    async fn download_and_verify_asset(
        &self,
        app: &AppHandle,
        download_url: &str,
        asset_name: &str,
        expected_size: Option<u64>,
        expected_sha256: Option<&str>,
        dest_path: &Path,
    ) -> Result<(), String> {
        emit_progress(
            app,
            "downloading",
            format!("正在从 GitHub 下载更新包 {asset_name}..."),
            Some(0),
            expected_size,
            Some(0.0),
        );

        let mut resp = self
            .http
            .get(download_url)
            .send()
            .await
            .map_err(|e| format!("连接 GitHub 下载节点失败: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!(
                "下载更新包失败 (HTTP {})",
                resp.status().as_u16()
            ));
        }

        let total_bytes = resp.content_length().or(expected_size);
        let mut file = tokio::fs::File::create(dest_path)
            .await
            .map_err(|e| format!("创建本地更新包文件失败: {e}"))?;

        let mut hasher = Sha256::new();
        let mut downloaded: u64 = 0;
        let mut last_emit = Instant::now() - Duration::from_secs(1);

        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("下载过程中连接中断: {e}"))?
        {
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("写入本地更新包失败: {e}"))?;
            hasher.update(&chunk);
            downloaded += chunk.len() as u64;

            if last_emit.elapsed() >= Duration::from_millis(80) {
                last_emit = Instant::now();
                let pct = total_bytes
                    .filter(|&t| t > 0)
                    .map(|t| ((downloaded as f64 / t as f64) * 100.0).min(100.0));
                emit_progress(
                    app,
                    "downloading",
                    format!("正在下载 {asset_name}..."),
                    Some(downloaded),
                    total_bytes,
                    pct,
                );
            }
        }

        file.flush()
            .await
            .map_err(|e| format!("刷新更新包缓存失败: {e}"))?;
        drop(file);

        if downloaded < 64 * 1024 {
            return Err("下载的安装包体积异常偏小，可能网络被劫持或下载不完整".to_string());
        }

        emit_progress(
            app,
            "verifying",
            "下载完成，正在进行 SHA-256 完整性校验...",
            Some(downloaded),
            total_bytes.or(Some(downloaded)),
            Some(100.0),
        );

        let actual_sha256 = to_lower_hex(&hasher.finalize());
        if let Some(expected) = expected_sha256 {
            let expected_clean = expected.trim().to_ascii_lowercase();
            if !expected_clean.is_empty() && actual_sha256 != expected_clean {
                return Err(format!(
                    "安装包 SHA-256 校验不一致（期望 {}…，实际 {}…），已拒绝安装",
                    &expected_clean[..expected_clean.len().min(12)],
                    &actual_sha256[..actual_sha256.len().min(12)]
                ));
            }
        }

        Ok(())
    }

    #[cfg(target_os = "windows")]
    async fn stage_extracted_update(
        &self,
        app: &AppHandle,
        probe: &InstallProbe,
        staging_dir: &Path,
        archive_path: &Path,
        _channel: &str,
    ) -> Result<PreparedUpdate, String> {
        emit_progress(
            app,
            "extracting",
            "SHA-256 校验通过，正在解压并校验新版可执行文件...",
            None,
            None,
            Some(100.0),
        );

        let extract_dir = staging_dir.join("extracted");
        tokio::fs::create_dir_all(&extract_dir)
            .await
            .map_err(|e| format!("创建解压目录失败: {e}"))?;

        let expand_cmd = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            escape_ps_single_quoted(&archive_path.to_string_lossy()),
            escape_ps_single_quoted(&extract_dir.to_string_lossy())
        );

        let out = tokio::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &expand_cmd,
            ])
            .creation_flags(WIN_CREATE_NO_WINDOW)
            .output()
            .await
            .map_err(|e| format!("调用系统解压组件失败: {e}"))?;

        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("解压更新压缩包失败: {}", stderr.trim()));
        }

        let staged_exe = find_windows_exe_in_dir(&extract_dir)
            .ok_or_else(|| "更新包内未找到有效的 XiZiTerm.exe 可执行文件".to_string())?;
        let exe_meta = tokio::fs::metadata(&staged_exe)
            .await
            .map_err(|e| format!("读取新版可执行文件信息失败: {e}"))?;
        if exe_meta.len() < 1_000_000 {
            return Err("解压后的新版可执行文件大小异常，已中止替换".to_string());
        }

        let target_exe = PathBuf::from(&probe.exe_path);
        if !target_exe.is_file() {
            return Err(format!(
                "无法定位当前运行程序路径: {}",
                target_exe.to_string_lossy()
            ));
        }

        let target_pid = std::process::id();
        let ps_content = format!(
            "\u{FEFF}$ErrorActionPreference = 'Stop'\r\n\
$TargetPid = {target_pid}\r\n\
$StagedExe = '{staged}'\r\n\
$TargetExe = '{target}'\r\n\
$StagingDir = '{staging}'\r\n\
$LogFile = Join-Path $env:TEMP 'xiziterm-updater.log'\r\n\
\"[$(Get-Date -Format o)] GitHub portable updater waiting for PID $TargetPid...\" | Out-File -FilePath $LogFile -Encoding utf8\r\n\
try {{ Wait-Process -Id $TargetPid -Timeout 20 -ErrorAction SilentlyContinue }} catch {{}}\r\n\
for ($i = 0; $i -lt 30; $i++) {{\r\n\
  Start-Sleep -Milliseconds 300\r\n\
  try {{\r\n\
    Copy-Item -LiteralPath $StagedExe -Destination $TargetExe -Force\r\n\
    \"[$(Get-Date -Format o)] Replaced $TargetExe successfully.\" | Out-File -FilePath $LogFile -Append -Encoding utf8\r\n\
    break\r\n\
  }} catch {{\r\n\
    \"[$(Get-Date -Format o)] Retry $($i + 1): $($_.Exception.Message)\" | Out-File -FilePath $LogFile -Append -Encoding utf8\r\n\
  }}\r\n\
}}\r\n\
if (Test-Path -LiteralPath $TargetExe) {{\r\n\
  Start-Process -FilePath $TargetExe -WorkingDirectory (Split-Path -Parent $TargetExe)\r\n\
}}\r\n\
Remove-Item -LiteralPath $StagingDir -Recurse -Force -ErrorAction SilentlyContinue\r\n\
Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue\r\n",
            staged = escape_ps_single_quoted(&staged_exe.to_string_lossy()),
            target = escape_ps_single_quoted(&target_exe.to_string_lossy()),
            staging = escape_ps_single_quoted(&staging_dir.to_string_lossy()),
        );

        let script_path =
            std::env::temp_dir().join(format!("xiziterm-portable-upgrade-{}.ps1", Uuid::new_v4()));
        tokio::fs::write(&script_path, ps_content.as_bytes())
            .await
            .map_err(|e| format!("写入热替换脚本失败: {e}"))?;

        Ok(PreparedUpdate::WindowsPowerShellScript { script_path })
    }

    #[cfg(target_os = "macos")]
    async fn stage_extracted_update(
        &self,
        app: &AppHandle,
        probe: &InstallProbe,
        staging_dir: &Path,
        archive_path: &Path,
        _channel: &str,
    ) -> Result<PreparedUpdate, String> {
        emit_progress(
            app,
            "extracting",
            "SHA-256 校验通过，正在解包新版 XiZiTerm.app...",
            None,
            None,
            Some(100.0),
        );

        let extract_dir = staging_dir.join("extracted");
        tokio::fs::create_dir_all(&extract_dir)
            .await
            .map_err(|e| format!("创建解压目录失败: {e}"))?;

        let out = tokio::process::Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(archive_path)
            .arg(&extract_dir)
            .output()
            .await
            .map_err(|e| format!("调用 ditto 解压失败: {e}"))?;

        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("解压 macOS 更新包失败: {}", stderr.trim()));
        }

        let staged_app = extract_dir.join("XiZiTerm.app");
        if !staged_app.join("Contents").join("MacOS").is_dir() {
            return Err("更新包内未找到完整的 XiZiTerm.app 应用包".to_string());
        }

        let _ = tokio::process::Command::new("/usr/bin/xattr")
            .args(["-cr"])
            .arg(&staged_app)
            .output()
            .await;

        let target_app = resolve_macos_app_bundle(Path::new(&probe.exe_path))
            .ok_or_else(|| "无法定位当前运行的 XiZiTerm.app 路径".to_string())?;
        let backup_app = target_app.with_extension("app.bak");
        let target_pid = std::process::id();

        let sh_content = format!(
            "#!/bin/sh\n\
LOG=\"/tmp/xiziterm-updater.log\"\n\
echo \"[$(date)] macOS updater waiting for PID {target_pid}...\" > \"$LOG\"\n\
i=0\n\
while kill -0 {target_pid} 2>/dev/null && [ $i -lt 60 ]; do\n\
  sleep 0.3\n\
  i=$((i + 1))\n\
done\n\
sleep 0.4\n\
rm -rf {backup} 2>/dev/null || true\n\
if mv {target} {backup} >> \"$LOG\" 2>&1; then\n\
  if /usr/bin/ditto {staged} {target} >> \"$LOG\" 2>&1; then\n\
    rm -rf {backup} 2>/dev/null || true\n\
  else\n\
    mv {backup} {target} 2>/dev/null || true\n\
  fi\n\
fi\n\
/usr/bin/xattr -cr {target} 2>/dev/null || true\n\
/usr/bin/codesign --force --deep --sign - {target} 2>/dev/null || true\n\
/usr/bin/open {target}\n\
rm -rf {staging} 2>/dev/null || true\n\
rm -f \"$0\"\n",
            target = escape_sh_single_quoted(&target_app.to_string_lossy()),
            backup = escape_sh_single_quoted(&backup_app.to_string_lossy()),
            staged = escape_sh_single_quoted(&staged_app.to_string_lossy()),
            staging = escape_sh_single_quoted(&staging_dir.to_string_lossy()),
        );

        let script_path =
            std::env::temp_dir().join(format!("xiziterm-app-upgrade-{}.sh", Uuid::new_v4()));
        write_executable_shell_script(&script_path, &sh_content).await?;

        Ok(PreparedUpdate::UnixShellScript { script_path })
    }

    #[cfg(target_os = "linux")]
    async fn stage_extracted_update(
        &self,
        app: &AppHandle,
        probe: &InstallProbe,
        staging_dir: &Path,
        archive_path: &Path,
        channel: &str,
    ) -> Result<PreparedUpdate, String> {
        use std::os::unix::fs::PermissionsExt;

        emit_progress(
            app,
            "extracting",
            "SHA-256 校验通过，正在准备 Linux 升级替换脚本...",
            None,
            None,
            Some(100.0),
        );

        let target_pid = std::process::id();
        let sh_content = if channel == "github-deb" {
            format!(
                "#!/bin/sh\n\
i=0\n\
while kill -0 {target_pid} 2>/dev/null && [ $i -lt 60 ]; do\n\
  sleep 0.3\n\
  i=$((i + 1))\n\
done\n\
pkexec dpkg -i {deb} >/tmp/xiziterm-updater.log 2>&1\n\
nohup xiziterm >/dev/null 2>&1 &\n\
rm -rf {staging} 2>/dev/null || true\n\
rm -f \"$0\"\n",
                deb = escape_sh_single_quoted(&archive_path.to_string_lossy()),
                staging = escape_sh_single_quoted(&staging_dir.to_string_lossy()),
            )
        } else {
            let mut perms = tokio::fs::metadata(archive_path)
                .await
                .map_err(|e| format!("读取 AppImage 权限失败: {e}"))?
                .permissions();
            perms.set_mode(0o755);
            tokio::fs::set_permissions(archive_path, perms)
                .await
                .map_err(|e| format!("设置 AppImage 可执行权限失败: {e}"))?;

            let target_appimage = probe
                .appimage_env
                .clone()
                .unwrap_or_else(|| probe.exe_path.clone());

            format!(
                "#!/bin/sh\n\
i=0\n\
while kill -0 {target_pid} 2>/dev/null && [ $i -lt 60 ]; do\n\
  sleep 0.3\n\
  i=$((i + 1))\n\
done\n\
sleep 0.4\n\
mv -f {staged} {target} >/tmp/xiziterm-updater.log 2>&1\n\
chmod +x {target} 2>/dev/null || true\n\
nohup {target} >/dev/null 2>&1 &\n\
rm -rf {staging} 2>/dev/null || true\n\
rm -f \"$0\"\n",
                staged = escape_sh_single_quoted(&archive_path.to_string_lossy()),
                target = escape_sh_single_quoted(&target_appimage),
                staging = escape_sh_single_quoted(&staging_dir.to_string_lossy()),
            )
        };

        let script_path =
            std::env::temp_dir().join(format!("xiziterm-linux-upgrade-{}.sh", Uuid::new_v4()));
        write_executable_shell_script(&script_path, &sh_content).await?;

        Ok(PreparedUpdate::UnixShellScript { script_path })
    }

    pub fn spawn_prepared_restart(&self, prepared: PreparedUpdate) -> Result<(), String> {
        match prepared {
            #[cfg(target_os = "windows")]
            PreparedUpdate::WindowsPowerShellScript { script_path } => {
                use std::os::windows::process::CommandExt;

                std::process::Command::new("powershell.exe")
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-WindowStyle",
                        "Hidden",
                        "-ExecutionPolicy",
                        "Bypass",
                        "-File",
                    ])
                    .arg(&script_path)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .creation_flags(WIN_CREATE_NO_WINDOW | WIN_CREATE_NEW_PROCESS_GROUP)
                    .spawn()
                    .map_err(|e| {
                        self.installing.store(false, AtomicOrdering::SeqCst);
                        format!("启动后台升级替换进程失败: {e}")
                    })?;
                Ok(())
            }
            #[cfg(not(target_os = "windows"))]
            PreparedUpdate::UnixShellScript { script_path } => {
                std::process::Command::new("/bin/sh")
                    .arg(&script_path)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|e| {
                        self.installing.store(false, AtomicOrdering::SeqCst);
                        format!("启动后台升级脚本失败: {e}")
                    })?;
                Ok(())
            }
        }
    }
}

pub fn open_external_url(raw_url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(raw_url.trim())
        .map_err(|_| "无效的 URL 链接格式".to_string())?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err("仅允许在系统浏览器中打开 http/https 链接".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", parsed.as_str()])
            .creation_flags(WIN_CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("打开系统默认浏览器失败: {e}"))?;
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg(parsed.as_str())
            .spawn()
            .map_err(|e| format!("打开默认浏览器失败: {e}"))?;
    }

    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(parsed.as_str())
            .spawn()
            .map_err(|e| format!("调用 xdg-open 打开浏览器失败: {e}"))?;
    }

    Ok(())
}

pub fn emit_progress(
    app: &AppHandle,
    phase: &str,
    message: impl Into<String>,
    downloaded_bytes: Option<u64>,
    total_bytes: Option<u64>,
    percent: Option<f64>,
) {
    let _ = app.emit(
        IPC_EVENT_APP_UPDATE_PROGRESS,
        AppUpdateProgressEvent {
            phase: phase.to_string(),
            message: message.into(),
            downloaded_bytes,
            total_bytes,
            percent,
        },
    );
}

fn detect_install_probe() -> InstallProbe {
    let exe_buf = std::env::current_exe().unwrap_or_default();
    let has_scoop_markers = exe_buf
        .parent()
        .map(|dir| dir.join("install.json").is_file() && dir.join("manifest.json").is_file())
        .unwrap_or(false);

    let has_homebrew_caskroom = Path::new("/opt/homebrew/Caskroom/xiziterm").is_dir()
        || Path::new("/usr/local/Caskroom/xiziterm").is_dir();

    let homebrew_bin = [
        "/opt/homebrew/bin/brew",
        "/usr/local/bin/brew",
        "/home/linuxbrew/.linuxbrew/bin/brew",
    ]
    .into_iter()
    .find(|p| Path::new(p).is_file())
    .map(ToString::to_string);

    let appimage_env = std::env::var("APPIMAGE")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());

    InstallProbe {
        os: std::env::consts::OS.to_string(),
        is_debug: cfg!(debug_assertions),
        exe_path: exe_buf.to_string_lossy().to_string(),
        has_scoop_markers,
        has_homebrew_caskroom,
        homebrew_bin,
        appimage_env,
    }
}

pub fn classify_install_channel(probe: &InstallProbe) -> DetectedChannel {
    let norm = probe.exe_path.replace('\\', "/").to_ascii_lowercase();

    if probe.is_debug || norm.contains("/target/debug/") {
        return DetectedChannel {
            channel: "dev".to_string(),
            label: "本地开发调试模式".to_string(),
            update_strategy: "manual".to_string(),
            package_manager_command: None,
        };
    }

    match probe.os.as_str() {
        "windows" => {
            if norm.contains("/scoop/apps/xiziterm/") || probe.has_scoop_markers {
                DetectedChannel {
                    channel: "scoop".to_string(),
                    label: "Scoop 包管理器".to_string(),
                    update_strategy: "package-manager".to_string(),
                    package_manager_command: Some("scoop update xiziterm".to_string()),
                }
            } else {
                DetectedChannel {
                    channel: "github-portable".to_string(),
                    label: "GitHub 独立便携版 (.exe)".to_string(),
                    update_strategy: "github-download".to_string(),
                    package_manager_command: None,
                }
            }
        }
        "macos" => {
            if (probe.has_homebrew_caskroom || norm.contains("/caskroom/xiziterm/"))
                && probe.homebrew_bin.is_some()
            {
                DetectedChannel {
                    channel: "homebrew".to_string(),
                    label: "Homebrew Cask".to_string(),
                    update_strategy: "package-manager".to_string(),
                    package_manager_command: Some("brew upgrade --cask xiziterm".to_string()),
                }
            } else {
                DetectedChannel {
                    channel: "github-macos-app".to_string(),
                    label: "GitHub 官方发行版 (.app)".to_string(),
                    update_strategy: "github-download".to_string(),
                    package_manager_command: None,
                }
            }
        }
        "linux" => {
            if probe.appimage_env.is_some() || norm.ends_with(".appimage") {
                DetectedChannel {
                    channel: "github-appimage".to_string(),
                    label: "GitHub AppImage 便携包".to_string(),
                    update_strategy: "github-download".to_string(),
                    package_manager_command: None,
                }
            } else if norm.starts_with("/usr/bin/")
                || norm.starts_with("/usr/local/bin/")
                || norm.starts_with("/opt/")
            {
                DetectedChannel {
                    channel: "github-deb".to_string(),
                    label: "GitHub Debian/Ubuntu 安装包 (.deb)".to_string(),
                    update_strategy: "github-download".to_string(),
                    package_manager_command: None,
                }
            } else {
                DetectedChannel {
                    channel: "github-appimage".to_string(),
                    label: "GitHub 官方发行版 (Linux)".to_string(),
                    update_strategy: "github-download".to_string(),
                    package_manager_command: None,
                }
            }
        }
        _ => DetectedChannel {
            channel: "dev".to_string(),
            label: "未知平台".to_string(),
            update_strategy: "manual".to_string(),
            package_manager_command: None,
        },
    }
}

pub fn select_release_asset<'a>(
    assets: &'a [GithubReleaseAsset],
    os: &str,
    arch: &str,
    channel: &str,
) -> Option<&'a GithubReleaseAsset> {
    let find_matching = |pred: &dyn Fn(&str) -> bool| -> Option<&'a GithubReleaseAsset> {
        assets
            .iter()
            .find(|a| pred(&a.name.to_ascii_lowercase()))
    };

    match os {
        "windows" => {
            if arch == "aarch64" {
                if let Some(a) = find_matching(&|n| n.contains("win-arm64") && n.ends_with(".zip"))
                {
                    return Some(a);
                }
            }
            find_matching(&|n| n.contains("win-x64") && n.ends_with(".zip"))
                .or_else(|| find_matching(&|n| n.contains("win") && n.ends_with(".zip")))
        }
        "macos" => {
            if arch == "aarch64" {
                find_matching(&|n| !n.contains("-win-") && n.ends_with("-arm64.zip"))
                    .or_else(|| find_matching(&|n| !n.contains("-win-") && n.ends_with("-arm64.dmg")))
            } else {
                find_matching(&|n| !n.contains("-win-") && n.ends_with("-x64.zip"))
                    .or_else(|| find_matching(&|n| !n.contains("-win-") && n.ends_with("-x64.dmg")))
            }
        }
        "linux" => {
            if channel == "github-deb" {
                find_matching(&|n| n.ends_with(".deb"))
                    .or_else(|| find_matching(&|n| n.ends_with(".appimage")))
            } else {
                find_matching(&|n| n.ends_with(".appimage"))
                    .or_else(|| find_matching(&|n| n.ends_with(".deb")))
            }
        }
        _ => None,
    }
}

pub fn strip_v_prefix(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

pub fn compare_semver(a: &str, b: &str) -> Ordering {
    let (a_nums, a_pre) = parse_semver_parts(a);
    let (b_nums, b_pre) = parse_semver_parts(b);

    let max_len = a_nums.len().max(b_nums.len()).max(3);
    for idx in 0..max_len {
        let av = a_nums.get(idx).copied().unwrap_or(0);
        let bv = b_nums.get(idx).copied().unwrap_or(0);
        match av.cmp(&bv) {
            Ordering::Equal => continue,
            non_eq => return non_eq,
        }
    }

    match (a_pre, b_pre) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(ap), Some(bp)) => ap.cmp(bp),
    }
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    compare_semver(latest, current) == Ordering::Greater
}

fn parse_semver_parts(raw: &str) -> (Vec<u64>, Option<&str>) {
    let s = raw.trim();
    let s = s
        .strip_prefix('v')
        .or_else(|| s.strip_prefix('V'))
        .unwrap_or(s)
        .trim();
    let without_build = s.split('+').next().unwrap_or(s);
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (without_build, None),
    };
    let nums = core
        .split('.')
        .map(|part| part.trim().parse::<u64>().unwrap_or(0))
        .collect();
    (nums, pre)
}

fn parse_sha256_digest(digest: Option<&str>) -> Option<String> {
    let d = digest?.trim();
    let hex = d
        .strip_prefix("sha256:")
        .or_else(|| d.strip_prefix("SHA256:"))
        .unwrap_or(d)
        .trim()
        .to_ascii_lowercase();
    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex)
    } else {
        None
    }
}

fn to_lower_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(target_os = "windows")]
fn escape_ps_single_quoted(s: &str) -> String {
    s.replace('\'', "''")
}

#[cfg(target_os = "windows")]
fn resolve_scoop_paths(current_exe: &Path) -> (Option<PathBuf>, PathBuf) {
    let mut app_dir: Option<PathBuf> = None;

    for anc in current_exe.ancestors() {
        let name_eq = anc
            .file_name()
            .map(|n| n.to_string_lossy().eq_ignore_ascii_case("xiziterm"))
            .unwrap_or(false);
        let parent_is_apps = anc
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().eq_ignore_ascii_case("apps"))
            .unwrap_or(false);
        if name_eq && parent_is_apps {
            app_dir = Some(anc.to_path_buf());
            break;
        }
    }

    if app_dir.is_none() {
        if let Some(exe_dir) = current_exe.parent() {
            if exe_dir.join("install.json").is_file() {
                app_dir = exe_dir.parent().map(Path::to_path_buf);
            }
        }
    }

    let relaunch_exe = app_dir
        .as_ref()
        .map(|d| d.join("current").join("XiZiTerm.exe"))
        .unwrap_or_else(|| current_exe.to_path_buf());

    let scoop_ps1 = app_dir
        .as_ref()
        .and_then(|d| d.parent())
        .and_then(|apps| apps.parent())
        .and_then(|scoop_root| {
            let candidate1 = scoop_root
                .join("apps")
                .join("scoop")
                .join("current")
                .join("bin")
                .join("scoop.ps1");
            let candidate2 = scoop_root.join("shims").join("scoop.ps1");
            if candidate1.is_file() {
                Some(candidate1)
            } else if candidate2.is_file() {
                Some(candidate2)
            } else {
                None
            }
        });

    (scoop_ps1, relaunch_exe)
}

#[cfg(target_os = "windows")]
fn find_windows_exe_in_dir(root: &Path) -> Option<PathBuf> {
    let direct = root.join("XiZiTerm.exe");
    if direct.is_file() {
        return Some(direct);
    }
    let direct_lower = root.join("xiziterm.exe");
    if direct_lower.is_file() {
        return Some(direct_lower);
    }

    let entries = std::fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_windows_exe_in_dir(&path) {
                return Some(found);
            }
        } else if path
            .extension()
            .map(|e| e.to_string_lossy().eq_ignore_ascii_case("exe"))
            .unwrap_or(false)
        {
            return Some(path);
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
fn escape_sh_single_quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

#[cfg(not(target_os = "windows"))]
fn resolve_macos_app_bundle(exe_path: &Path) -> Option<PathBuf> {
    for anc in exe_path.ancestors() {
        if anc
            .extension()
            .map(|e| e.to_string_lossy().eq_ignore_ascii_case("app"))
            .unwrap_or(false)
        {
            return Some(anc.to_path_buf());
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
async fn write_executable_shell_script(path: &Path, content: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    tokio::fs::write(path, content.as_bytes())
        .await
        .map_err(|e| format!("写入升级辅助脚本失败: {e}"))?;
    let mut perms = tokio::fs::metadata(path)
        .await
        .map_err(|e| format!("读取升级脚本权限失败: {e}"))?
        .permissions();
    perms.set_mode(0o755);
    tokio::fs::set_permissions(path, perms)
        .await
        .map_err(|e| format!("设置升级脚本执行权限失败: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_multi_digit_and_prerelease() {
        assert!(is_newer_version("0.2.2", "0.2.3"));
        assert!(is_newer_version("v0.2.2", "v0.2.10"));
        assert!(is_newer_version("0.2.9", "0.3.0"));
        assert!(!is_newer_version("0.2.2", "0.2.2"));
        assert!(!is_newer_version("0.2.3", "0.2.2"));
        assert!(is_newer_version("0.2.3-rc.1", "0.2.3"));
        assert!(!is_newer_version("0.2.3", "0.2.3-beta.1"));
    }

    #[test]
    fn channel_detection_distinguishes_scoop_brew_and_github_packages() {
        let win_scoop = InstallProbe {
            os: "windows".to_string(),
            is_debug: false,
            exe_path: r"C:\Users\zcc\scoop\apps\xiziterm\current\XiZiTerm.exe".to_string(),
            has_scoop_markers: true,
            has_homebrew_caskroom: false,
            homebrew_bin: None,
            appimage_env: None,
        };
        let c1 = classify_install_channel(&win_scoop);
        assert_eq!(c1.channel, "scoop");
        assert_eq!(c1.update_strategy, "package-manager");
        assert_eq!(
            c1.package_manager_command.as_deref(),
            Some("scoop update xiziterm")
        );

        let win_custom_scoop = InstallProbe {
            os: "windows".to_string(),
            is_debug: false,
            exe_path: r"D:\CustomTools\apps\xiziterm\0.2.2\XiZiTerm.exe".to_string(),
            has_scoop_markers: true,
            has_homebrew_caskroom: false,
            homebrew_bin: None,
            appimage_env: None,
        };
        assert_eq!(classify_install_channel(&win_custom_scoop).channel, "scoop");

        let win_portable = InstallProbe {
            os: "windows".to_string(),
            is_debug: false,
            exe_path: r"D:\Apps\XiZiTerm\XiZiTerm.exe".to_string(),
            has_scoop_markers: false,
            has_homebrew_caskroom: false,
            homebrew_bin: None,
            appimage_env: None,
        };
        let c2 = classify_install_channel(&win_portable);
        assert_eq!(c2.channel, "github-portable");
        assert_eq!(c2.update_strategy, "github-download");

        let mac_brew = InstallProbe {
            os: "macos".to_string(),
            is_debug: false,
            exe_path: "/Applications/XiZiTerm.app/Contents/MacOS/xiziterm".to_string(),
            has_scoop_markers: false,
            has_homebrew_caskroom: true,
            homebrew_bin: Some("/opt/homebrew/bin/brew".to_string()),
            appimage_env: None,
        };
        let c3 = classify_install_channel(&mac_brew);
        assert_eq!(c3.channel, "homebrew");
        assert_eq!(c3.update_strategy, "package-manager");

        let mac_dmg = InstallProbe {
            os: "macos".to_string(),
            is_debug: false,
            exe_path: "/Applications/XiZiTerm.app/Contents/MacOS/xiziterm".to_string(),
            has_scoop_markers: false,
            has_homebrew_caskroom: false,
            homebrew_bin: Some("/opt/homebrew/bin/brew".to_string()),
            appimage_env: None,
        };
        assert_eq!(classify_install_channel(&mac_dmg).channel, "github-macos-app");

        let linux_appimage = InstallProbe {
            os: "linux".to_string(),
            is_debug: false,
            exe_path: "/tmp/.mount_XiZiTe1234/usr/bin/xiziterm".to_string(),
            has_scoop_markers: false,
            has_homebrew_caskroom: false,
            homebrew_bin: None,
            appimage_env: Some("/home/user/Apps/XiZiTerm-0.2.2-x86_64.AppImage".to_string()),
        };
        assert_eq!(
            classify_install_channel(&linux_appimage).channel,
            "github-appimage"
        );

        let linux_deb = InstallProbe {
            os: "linux".to_string(),
            is_debug: false,
            exe_path: "/usr/bin/xiziterm".to_string(),
            has_scoop_markers: false,
            has_homebrew_caskroom: false,
            homebrew_bin: None,
            appimage_env: None,
        };
        assert_eq!(classify_install_channel(&linux_deb).channel, "github-deb");
    }

    #[test]
    fn release_asset_selector_picks_correct_platform_package() {
        let assets = vec![
            GithubReleaseAsset {
                name: "XiZiTerm-0.2.3-win-x64.zip".to_string(),
                browser_download_url: "https://example.com/win.zip".to_string(),
                size: 5_000_000,
                digest: Some(
                    "sha256:cc83b8f9e19a0b134e17bc462947231acfa896fdb2f6d8ce2a01bdf3bb6b3bda"
                        .to_string(),
                ),
            },
            GithubReleaseAsset {
                name: "XiZiTerm-0.2.3-arm64.dmg".to_string(),
                browser_download_url: "https://example.com/mac-arm.dmg".to_string(),
                size: 6_000_000,
                digest: None,
            },
            GithubReleaseAsset {
                name: "XiZiTerm-0.2.3-arm64.zip".to_string(),
                browser_download_url: "https://example.com/mac-arm.zip".to_string(),
                size: 5_800_000,
                digest: None,
            },
            GithubReleaseAsset {
                name: "XiZiTerm-0.2.3-x64.zip".to_string(),
                browser_download_url: "https://example.com/mac-x64.zip".to_string(),
                size: 6_100_000,
                digest: None,
            },
            GithubReleaseAsset {
                name: "XiZiTerm-0.2.3-x86_64.AppImage".to_string(),
                browser_download_url: "https://example.com/linux.AppImage".to_string(),
                size: 70_000_000,
                digest: None,
            },
            GithubReleaseAsset {
                name: "XiZiTerm-0.2.3-amd64.deb".to_string(),
                browser_download_url: "https://example.com/linux.deb".to_string(),
                size: 8_000_000,
                digest: None,
            },
        ];

        assert_eq!(
            select_release_asset(&assets, "windows", "x86_64", "github-portable")
                .map(|a| a.name.as_str()),
            Some("XiZiTerm-0.2.3-win-x64.zip")
        );
        assert_eq!(
            select_release_asset(&assets, "macos", "aarch64", "github-macos-app")
                .map(|a| a.name.as_str()),
            Some("XiZiTerm-0.2.3-arm64.zip")
        );
        assert_eq!(
            select_release_asset(&assets, "macos", "x86_64", "github-macos-app")
                .map(|a| a.name.as_str()),
            Some("XiZiTerm-0.2.3-x64.zip")
        );
        assert_eq!(
            select_release_asset(&assets, "linux", "x86_64", "github-appimage")
                .map(|a| a.name.as_str()),
            Some("XiZiTerm-0.2.3-x86_64.AppImage")
        );
        assert_eq!(
            select_release_asset(&assets, "linux", "x86_64", "github-deb")
                .map(|a| a.name.as_str()),
            Some("XiZiTerm-0.2.3-amd64.deb")
        );
        assert_eq!(
            parse_sha256_digest(assets[0].digest.as_deref()).as_deref(),
            Some("cc83b8f9e19a0b134e17bc462947231acfa896fdb2f6d8ce2a01bdf3bb6b3bda")
        );
    }
}
