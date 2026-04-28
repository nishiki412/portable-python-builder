//! wheel の解決・取得を担当するモジュール。
//!
//! 設計方針:
//!   - 解決器は **pip** を主軸にする（uv は前提にしない）。
//!     ビルド側 PC に何らかの Python さえあれば動く構成を最優先。
//!   - 依存解決そのものは枯れた `pip download` / `pip install --target` に委譲する。
//!   - クロスビルド向けに `--platform / --python-version / --abi /
//!     --implementation / --only-binary=:all:` を必ず指定する。
//!   - sdist フォールバックは禁止する。配布先 OS 向け wheel が無いパッケージは
//!     明示的にエラーにする（社内配布先でのコンパイル失敗を防ぐ）。
//!   - PBS install_only バンドルには pip / ensurepip が同梱されているので、
//!     wheelhouse モードでは配布先で `python -m pip install --no-index
//!     --find-links wheels/ ...` が使える。

use anyhow::{Context, Result, bail};
use std::path::Path;
use std::process::Command;

use crate::config::BuildConfig;

/// pip download に渡すプラットフォームタグを target triple から導出する。
/// PBS install_only ビルドの実情に合わせた最小限のマッピング。
pub fn platform_tags(target: &str) -> Vec<String> {
    match target {
        // Windows 64bit
        "x86_64-pc-windows-msvc" => vec!["win_amd64".into()],
        // Linux glibc 64bit。manylinux 系を広めに許容する。
        "x86_64-unknown-linux-gnu" => vec![
            "manylinux2014_x86_64".into(),
            "manylinux_2_17_x86_64".into(),
            "manylinux_2_28_x86_64".into(),
            "linux_x86_64".into(),
        ],
        "aarch64-unknown-linux-gnu" => vec![
            "manylinux2014_aarch64".into(),
            "manylinux_2_17_aarch64".into(),
            "manylinux_2_28_aarch64".into(),
            "linux_aarch64".into(),
        ],
        "x86_64-apple-darwin" => vec!["macosx_10_12_x86_64".into()],
        "aarch64-apple-darwin" => vec!["macosx_11_0_arm64".into()],
        other => vec![other.to_string()],
    }
}

/// "3.12.7" -> ("3", "12") を取り出す。`--python-version` 用。
pub fn python_xy(version: &str) -> Result<(String, String)> {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() < 2 {
        bail!("python.version が X.Y.Z 形式ではない: {version}");
    }
    Ok((parts[0].into(), parts[1].into()))
}

/// 設定 -> 要件リスト（inline と requirements_file をマージ）。
pub fn collect_requirements(cfg: &BuildConfig) -> Result<Vec<String>> {
    let mut reqs = cfg.dependencies.requirements.clone();
    if let Some(req_file) = &cfg.dependencies.requirements_file {
        let content = std::fs::read_to_string(req_file)
            .with_context(|| format!("requirements_file の読込: {}", req_file.display()))?;
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            reqs.push(line.to_string());
        }
    }
    Ok(reqs)
}

/// ビルド側の pip 起動コマンド。`python3 -m pip` を最優先する。
/// 注意: ここで起動する Python は「ホスト側」の任意 Python で良い。
/// 解決のターゲットは `--python-version` / `--platform` で別途指定する。
pub fn pip_command() -> Result<Command> {
    let py = which::which("python3")
        .or_else(|_| which::which("python"))
        .context(
            "ビルド側に python3 / python が見つかりません。\n  \
             Python 3.10 以降をビルド機にインストールしてください",
        )?;
    let mut c = Command::new(py);
    c.args(["-m", "pip"]);
    Ok(c)
}

/// pip 共通の解決オプションを組み立てる。
/// `pip install --target` / `pip download` のどちらでも同一の引数で動く。
pub fn add_resolve_args(cmd: &mut Command, cfg: &BuildConfig) -> Result<()> {
    let (x, y) = python_xy(&cfg.python.version)?;
    cmd.args(["--python-version", &format!("{x}.{y}")]);
    cmd.args(["--implementation", "cp"]);
    cmd.args(["--abi", &format!("cp{x}{y}")]);
    for tag in platform_tags(&cfg.python.target) {
        cmd.args(["--platform", &tag]);
    }
    // sdist を絶対に許さない。
    cmd.args(["--only-binary=:all:"]);
    Ok(())
}

/// wheelhouse モード: `wheels/` ディレクトリへ wheel を集める。
pub fn download_to_wheelhouse(cfg: &BuildConfig, dest: &Path) -> Result<()> {
    let reqs = collect_requirements(cfg)?;
    if reqs.is_empty() {
        tracing::info!("依存指定なし。wheelhouse は空");
        std::fs::create_dir_all(dest)?;
        return Ok(());
    }
    std::fs::create_dir_all(dest)?;

    let mut cmd = pip_command()?;
    cmd.arg("download");
    cmd.args(["--dest", dest.to_str().context("non-utf8 path")?]);
    add_resolve_args(&mut cmd, cfg)?;
    for r in &reqs {
        cmd.arg(r);
    }

    tracing::info!("wheel を取得中 ({} 件) -> {}", reqs.len(), dest.display());
    let status = cmd.status().context("pip download の起動に失敗")?;
    if !status.success() {
        bail!(
            "pip download が失敗 (exit: {status}). \
             対象プラットフォーム向け wheel が無いパッケージが含まれていないか確認してください"
        );
    }
    Ok(())
}

