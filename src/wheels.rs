//! wheel の解決・取得を担当するモジュール。
//!
//! 設計方針:
//!   - 解決器は、展開済み PBS Python 自身の **pip** を主軸にする。
//!     ホスト側の Python / pip は使用しない。
//!   - 依存解決そのものは枯れた `pip download` / `pip install --target` に委譲する。
//!   - sdist フォールバックは禁止する。配布先 OS 向け wheel が無いパッケージは
//!     明示的にエラーにする（社内配布先でのコンパイル失敗を防ぐ）。
//!   - PBS install_only バンドルには pip / ensurepip が同梱されているので、
//!     wheelhouse モードでは配布先で `python -m pip install --no-index
//!     --find-links wheels/ ...` が使える。

use anyhow::{bail, Context, Result};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::config::{BuildConfig, TargetOs};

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

/// 展開済み PBS Python の pip 起動コマンドを作る。
/// pip が未初期化なら同じ Python の ensurepip で有効化し、最初に pip 自体も更新する。
pub fn bundled_pip_command(python_dir: &Path, os: TargetOs) -> Result<Command> {
    let python = bundled_python_path(python_dir, os);
    ensure_bundled_pip(&python)?;
    upgrade_bundled_pip(&python)?;

    let mut c = Command::new(python);
    c.args(["-m", "pip"]);
    Ok(c)
}

fn bundled_python_path(python_dir: &Path, os: TargetOs) -> std::path::PathBuf {
    match os {
        TargetOs::Windows => python_dir.join("python.exe"),
        TargetOs::Linux | TargetOs::Macos => python_dir.join("bin").join("python3"),
    }
}

fn ensure_bundled_pip(python: &Path) -> Result<()> {
    if command_ok(Command::new(python).args(["-m", "pip", "--version"])) {
        return Ok(());
    }

    let ensure_status = Command::new(python)
        .args(["-m", "ensurepip", "--upgrade"])
        .status()
        .with_context(|| {
            format!(
                "ダウンロードした Python を実行できません: {}\n  \
                 ホスト側 Python は使用しません。target OS/CPU がこのビルド機で実行可能か確認してください",
                python.display()
            )
        })?;
    if !ensure_status.success() {
        bail!("ダウンロードした Python の ensurepip が失敗しました (exit: {ensure_status})");
    }

    if !command_ok(Command::new(python).args(["-m", "pip", "--version"])) {
        bail!("ダウンロードした Python で pip を有効化できませんでした");
    }

    Ok(())
}

fn upgrade_bundled_pip(python: &Path) -> Result<()> {
    tracing::info!("バンドル内 pip を更新中");
    let status = Command::new(python)
        .args(["-m", "pip", "install", "--upgrade", "pip"])
        .status()
        .context("バンドル内 pip の更新に失敗")?;
    if !status.success() {
        bail!("バンドル内 pip の更新が失敗しました (exit: {status})");
    }
    Ok(())
}

fn command_ok(cmd: &mut Command) -> bool {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// wheelhouse モード: `wheels/` ディレクトリへ wheel を集める。
pub fn download_to_wheelhouse(
    cfg: &BuildConfig,
    python_dir: &Path,
    os: TargetOs,
    dest: &Path,
) -> Result<()> {
    let reqs = collect_requirements(cfg)?;
    if reqs.is_empty() {
        tracing::info!("依存指定なし。wheelhouse は空");
        std::fs::create_dir_all(dest)?;
        return Ok(());
    }
    std::fs::create_dir_all(dest)?;

    let mut cmd = bundled_pip_command(python_dir, os)?;
    cmd.arg("download");
    cmd.args(["--dest", dest.to_str().context("non-utf8 path")?]);
    cmd.arg("--only-binary=:all:");
    for r in &reqs {
        cmd.arg(r);
    }

    tracing::info!("wheel を取得中 ({} 件) -> {}", reqs.len(), dest.display());
    let status = cmd.status().context("pip download の起動に失敗")?;
    if !status.success() {
        bail!(
            "pip download が失敗 (exit: {status}). \
             ダウンロードした Python で実行できる対象向け wheel が無いパッケージが含まれていないか確認してください"
        );
    }
    Ok(())
}
