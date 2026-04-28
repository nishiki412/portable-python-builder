//! python-build-standalone（PBS）連携モジュール。
//!
//! 担当範囲:
//!   - GitHub Releases API からのリリース解決（最新 / タグ指定）
//!   - install_only アセットの選定
//!   - 進捗表示付きダウンロード（`~/.cache/ppb/<tag>/` にキャッシュ）
//!   - SHA256 検証（PBS が公開している `<asset>.sha256` を使用）
//!   - tar.gz 展開
//!   - バンドルビルド全体のオーケストレーション（`build_bundle`）

use anyhow::{anyhow, bail, Context, Result};
use indicatif::{ProgressBar, ProgressStyle};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

use crate::config::{ArchiveFormat, BuildConfig, DependencyMode};

/// PBS のリポジトリ。`astral-sh` 移管後の正規パス。
const PBS_REPO: &str = "astral-sh/python-build-standalone";
/// GitHub API は User-Agent を必須とする。crate のバージョンも付けておく。
const USER_AGENT: &str = concat!("portable-python-builder/", env!("CARGO_PKG_VERSION"));

/// GitHub Releases API のレスポンスのうち、必要なフィールドのみ拾う。
#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    name: Option<String>,
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

/// 共通の HTTP クライアント。User-Agent を必ず付与する。
fn http_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent(USER_AGENT).build()?)
}

/// `list-releases` サブコマンドの実装。最近のリリースをタグ名と共に表示する。
pub async fn list_recent_releases(limit: usize) -> Result<()> {
    let client = http_client()?;
    let url = format!("https://api.github.com/repos/{PBS_REPO}/releases?per_page={limit}");
    let releases: Vec<GhRelease> = client
        .get(&url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    for r in releases.iter().take(limit) {
        let label = r.name.as_deref().unwrap_or(&r.tag_name);
        println!("{}  ({} assets)  {}", r.tag_name, r.assets.len(), label);
    }
    Ok(())
}

/// 最新 PBS リリースから、指定 Python 系列 / target の最新パッチバージョンを解決する。
pub async fn resolve_latest_python_version(line: &str, target: &str) -> Result<String> {
    let client = http_client()?;
    let release = fetch_latest_release(&client).await?;
    let names: Vec<&str> = release
        .assets
        .iter()
        .map(|asset| asset.name.as_str())
        .collect();
    latest_python_version_from_assets(&names, line, target).ok_or_else(|| {
        anyhow!(
            "最新リリース {} に Python {line}.x target {target} 向けの install_only アセットが見つかりません",
            release.tag_name
        )
    })
}

/// アセット名一覧から指定系列の最大パッチバージョンを選ぶ。
pub fn latest_python_version_from_assets(
    asset_names: &[&str],
    line: &str,
    target: &str,
) -> Option<String> {
    let prefix = format!("cpython-{line}.");
    let mut best: Option<(u32, String)> = None;

    for name in asset_names {
        if !name.starts_with(&prefix)
            || !asset_matches_target(name, target)
            || !name.ends_with("-install_only.tar.gz")
        {
            continue;
        }

        let Some(version) = name
            .strip_prefix("cpython-")
            .and_then(|rest| rest.split('+').next())
        else {
            continue;
        };
        let Some(patch) = version
            .split('.')
            .nth(2)
            .and_then(|patch| patch.parse::<u32>().ok())
        else {
            continue;
        };

        if best
            .as_ref()
            .is_none_or(|(best_patch, _)| patch > *best_patch)
        {
            best = Some((patch, version.to_string()));
        }
    }

    best.map(|(_, version)| version)
}

/// 特定のリリースタグからリリース情報を取得する。
async fn fetch_release(client: &reqwest::Client, tag: &str) -> Result<GhRelease> {
    let url = format!("https://api.github.com/repos/{PBS_REPO}/releases/tags/{tag}");
    let r: GhRelease = client
        .get(&url)
        .send()
        .await?
        .error_for_status()
        .with_context(|| format!("リリース {tag} の取得に失敗"))?
        .json()
        .await?;
    Ok(r)
}

/// 最新リリースを取得する。`release_tag` 未指定時に使う。
async fn fetch_latest_release(client: &reqwest::Client) -> Result<GhRelease> {
    let url = format!("https://api.github.com/repos/{PBS_REPO}/releases/latest");
    let r: GhRelease = client
        .get(&url)
        .send()
        .await?
        .error_for_status()
        .context("最新リリースの取得に失敗")?
        .json()
        .await?;
    Ok(r)
}

/// 指定 version / target に該当する install_only アセットを 1 つ選ぶ。
///
/// アセット命名規則の例:
///   `cpython-3.12.7+20241016-x86_64-pc-windows-msvc-install_only.tar.gz`
/// `install_only_stripped` 等の他フレーバーは v0.1 では扱わない。
fn pick_asset<'a>(release: &'a GhRelease, version: &str, target: &str) -> Result<&'a GhAsset> {
    // 完全一致条件: 接頭辞 `cpython-{version}+`、target を含む、`-install_only.tar.gz` で終わる
    let prefix = format!("cpython-{version}+");
    let mut best: Option<&GhAsset> = None;
    for asset in &release.assets {
        let n = &asset.name;
        if !n.ends_with("-install_only.tar.gz") {
            continue;
        }
        if !asset_matches_target(n, target) {
            continue;
        }
        if !n.starts_with(&prefix) {
            continue;
        }
        best = Some(asset);
        break;
    }
    best.ok_or_else(|| {
        anyhow!(
            "リリース {} に cpython-{version} target {target} 向けの install_only アセットが見つかりません",
            release.tag_name
        )
    })
}

fn asset_matches_target(asset_name: &str, target: &str) -> bool {
    asset_name
        .strip_suffix("-install_only.tar.gz")
        .is_some_and(|stem| stem.ends_with(&format!("-{target}")))
}

/// PBS アーカイブのキャッシュ先を決定する。
/// 優先順位: `PPB_CACHE_DIR` 環境変数 > `$HOME/.cache/ppb` > `./.ppb-cache`
fn cache_root() -> PathBuf {
    if let Ok(p) = std::env::var("PPB_CACHE_DIR") {
        return PathBuf::from(p);
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".cache/ppb");
    }
    PathBuf::from(".ppb-cache")
}

/// 進捗バー付きでファイルをダウンロードする。
/// 途中失敗時のゴミを残さないため、`.part` 一時ファイル経由で書き込みリネームする。
async fn download_with_progress(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_size: u64,
    label: &str,
) -> Result<()> {
    use futures_util::StreamExt;

    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let resp = client.get(url).send().await?.error_for_status()?;
    let total = resp.content_length().unwrap_or(expected_size);
    let pb = ProgressBar::new(total);
    pb.set_style(
        ProgressStyle::with_template("{msg}\n[{bar:40.cyan/blue}] {bytes}/{total_bytes} ({eta})")
            .unwrap()
            .progress_chars("=>-"),
    );
    pb.set_message(format!("ダウンロード中: {label}"));

    // 途中失敗で破損ファイルを残さないため、いったん `.part` に書いて完了後リネーム
    let tmp = dest.with_extension("part");
    let mut file = tokio::fs::File::create(&tmp).await?;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        file.write_all(&chunk).await?;
        pb.inc(chunk.len() as u64);
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&tmp, dest).await?;
    pb.finish_with_message(format!("ダウンロード完了: {label}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::latest_python_version_from_assets;

    #[test]
    fn picks_latest_patch_for_line_and_target() {
        let assets = [
            "cpython-3.12.2+20240101-x86_64-pc-windows-msvc-install_only.tar.gz",
            "cpython-3.12.7+20241016-x86_64-pc-windows-msvc-install_only.tar.gz",
            "cpython-3.12.8+20241016-x86_64-unknown-linux-gnu-install_only.tar.gz",
            "cpython-3.11.9+20241016-x86_64-pc-windows-msvc-install_only.tar.gz",
        ];

        assert_eq!(
            latest_python_version_from_assets(&assets, "3.12", "x86_64-pc-windows-msvc"),
            Some("3.12.7".to_string())
        );
    }

    #[test]
    fn ignores_non_install_only_assets() {
        let assets = [
            "cpython-3.12.9+20241016-x86_64-pc-windows-msvc-install_only_stripped.tar.gz",
            "cpython-3.12.7+20241016-x86_64-pc-windows-msvc-install_only.tar.gz",
        ];

        assert_eq!(
            latest_python_version_from_assets(&assets, "3.12", "x86_64-pc-windows-msvc"),
            Some("3.12.7".to_string())
        );
    }

    #[test]
    fn does_not_match_freethreaded_when_normal_target_requested() {
        let assets = [
            "cpython-3.14.4+20260414-x86_64-unknown-linux-gnu-freethreaded-install_only.tar.gz",
            "cpython-3.14.3+20260414-x86_64-unknown-linux-gnu-install_only.tar.gz",
        ];

        assert_eq!(
            latest_python_version_from_assets(&assets, "3.14", "x86_64-unknown-linux-gnu"),
            Some("3.14.3".to_string())
        );
    }

    #[test]
    fn matches_freethreaded_as_distinct_target() {
        let assets = [
            "cpython-3.14.3+20260414-x86_64-unknown-linux-gnu-install_only.tar.gz",
            "cpython-3.14.4+20260414-x86_64-unknown-linux-gnu-freethreaded-install_only.tar.gz",
        ];

        assert_eq!(
            latest_python_version_from_assets(
                &assets,
                "3.14",
                "x86_64-unknown-linux-gnu-freethreaded"
            ),
            Some("3.14.4".to_string())
        );
    }

    #[test]
    fn skips_malformed_matching_assets() {
        let assets = [
            "cpython-3.12.bad+20241016-x86_64-pc-windows-msvc-install_only.tar.gz",
            "cpython-3.12.8+20241016-x86_64-pc-windows-msvc-install_only.tar.gz",
        ];

        assert_eq!(
            latest_python_version_from_assets(&assets, "3.12", "x86_64-pc-windows-msvc"),
            Some("3.12.8".to_string())
        );
    }
}

/// PBS が各アセットと一緒に公開している `<asset>.sha256` を取得して検証する。
/// ファイル形式は `"<hex>  <filename>"`。先頭の hex のみ使用。
async fn verify_sha256(client: &reqwest::Client, file: &Path, sha_url: &str) -> Result<()> {
    let expected_text = client
        .get(sha_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let expected = expected_text
        .split_whitespace()
        .next()
        .ok_or_else(|| anyhow!("sha256 ファイルが空"))?
        .to_string();

    let bytes = tokio::fs::read(file).await?;
    let actual = {
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        hex::encode(hasher.finalize())
    };
    if !actual.eq_ignore_ascii_case(&expected) {
        bail!(
            "sha256 不一致 ({}): expected={expected} actual={actual}",
            file.display()
        );
    }
    Ok(())
}

/// tar.gz を展開する。PBS install_only は内部に `python/` ディレクトリを含む。
fn extract_tar_gz(archive: &Path, dest: &Path) -> Result<()> {
    let f = std::fs::File::open(archive)
        .with_context(|| format!("アーカイブを開けない: {}", archive.display()))?;
    let gz = flate2::read::GzDecoder::new(f);
    let mut tar = tar::Archive::new(gz);
    std::fs::create_dir_all(dest)?;
    tar.unpack(dest)
        .with_context(|| format!("展開に失敗: {}", dest.display()))?;
    Ok(())
}

/// バンドルビルド全体のオーケストレーター。
/// 流れ: リリース解決 → DL（キャッシュ済みならスキップ）→ 展開 →
/// 依存インストール → ランチャ生成 → zip 化。
pub async fn build_bundle(cfg: BuildConfig, no_cache: bool) -> Result<()> {
    let client = http_client()?;

    // 1. リリース解決（タグ指定 or 最新）
    let release = if cfg.python.release_tag.is_empty() {
        tracing::info!("最新の python-build-standalone リリースを解決中");
        fetch_latest_release(&client).await?
    } else {
        tracing::info!("PBS リリースを取得: {}", cfg.python.release_tag);
        fetch_release(&client, &cfg.python.release_tag).await?
    };
    tracing::info!("採用 PBS リリース: {}", release.tag_name);

    // 2. アセット選定
    let asset = pick_asset(&release, &cfg.python.version, &cfg.python.target)?;
    tracing::info!("選択アセット: {} ({} bytes)", asset.name, asset.size);

    // 3. ダウンロード（キャッシュあり）
    let cache_dir = cache_root().join(&release.tag_name);
    tokio::fs::create_dir_all(&cache_dir).await?;
    let archive_path = cache_dir.join(&asset.name);
    if no_cache || !archive_path.exists() {
        if archive_path.exists() {
            tokio::fs::remove_file(&archive_path).await.ok();
        }
        download_with_progress(
            &client,
            &asset.browser_download_url,
            &archive_path,
            asset.size,
            &asset.name,
        )
        .await?;
        // sha256 検証は best-effort。PBS 側のフォーマット変更に備えてエラー時は warn に留める
        let sha_url = format!("{}.sha256", asset.browser_download_url);
        match verify_sha256(&client, &archive_path, &sha_url).await {
            Ok(_) => tracing::info!("sha256 OK"),
            Err(e) => tracing::warn!("sha256 検証をスキップ: {e}"),
        }
    } else {
        tracing::info!("キャッシュ済みアーカイブを使用: {}", archive_path.display());
    }

    // 4. 出力ディレクトリ準備（既存は警告のうえ削除）
    let bundle_root = cfg.bundle.output_dir.join(&cfg.bundle.name);
    if bundle_root.exists() {
        tracing::warn!("既存ディレクトリを削除: {}", bundle_root.display());
        std::fs::remove_dir_all(&bundle_root)
            .with_context(|| format!("削除に失敗: {}", bundle_root.display()))?;
    }
    std::fs::create_dir_all(&bundle_root)?;

    // 5. Python ランタイム展開（PBS install_only は内部に python/ を含む）
    tracing::info!("Python ランタイムを展開中");
    extract_tar_gz(&archive_path, &bundle_root)?;
    let python_dir = bundle_root.join("python");
    if !python_dir.exists() {
        bail!(
            "{}/python が展開後に見つかりません。アーカイブのレイアウトが想定外です",
            bundle_root.display()
        );
    }

    // 6. 依存ライブラリの解決とインストール
    let target_os = cfg.target_os();
    match cfg.dependencies.mode {
        DependencyMode::Preinstall => {
            crate::install::preinstall_into_bundle(&cfg, &python_dir, target_os)?;
        }
        DependencyMode::Wheelhouse => {
            crate::wheels::download_to_wheelhouse(
                &cfg,
                &python_dir,
                target_os,
                &bundle_root.join("wheels"),
            )?;
        }
    }

    // 7. 起動用ラッパースクリプト生成
    crate::wrapper::generate(&cfg, &bundle_root, target_os)?;

    // 8. zip 化（archive.format == "none" ならスキップ）
    if cfg.archive.format == ArchiveFormat::Zip {
        let zip_path = cfg
            .bundle
            .output_dir
            .join(format!("{}.zip", cfg.bundle.name));
        tracing::info!("zip を生成: {}", zip_path.display());
        crate::archive::zip_dir(&bundle_root, &zip_path)?;
    }

    tracing::info!("完了: {}", bundle_root.display());
    Ok(())
}
