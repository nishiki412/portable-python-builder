//! preinstall モード: wheel を site-packages に展開する。
//!
//! 展開済み PBS Python 自身の `pip` を使って `site-packages` へインストールする。
//! ホスト側の Python / pip は使用しない。
//!
//! 補足: PBS install_only バンドルには pip / ensurepip が同梱されているため、
//! 配布先でユーザーが追加パッケージを後入れすることも可能。
//! ppb はあくまで「初期同梱」のための仕組み。

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::{BuildConfig, TargetOs};

/// 配布先 OS / Python バージョンに対応する site-packages ディレクトリ。
/// 通常版 / freethreaded 版で `python3.14` / `python3.14t` のように差が出るため、
/// レイアウトを推測せず、展開済み Python の sysconfig に問い合わせる。
pub fn site_packages_path(python_dir: &Path, os: TargetOs) -> Result<PathBuf> {
    let python = crate::wheels::bundled_python_path(python_dir, os);
    let output = Command::new(&python)
        .args([
            "-c",
            "import sysconfig; print(sysconfig.get_path('purelib'), end='')",
        ])
        .output()
        .with_context(|| {
            format!(
                "ダウンロードした Python を実行できません: {}\n  \
                 ホスト側 Python は使用しません。target OS/CPU がこのビルド機で実行可能か確認してください",
                python.display()
            )
        })?;
    if !output.status.success() {
        bail!(
            "ダウンロードした Python から site-packages を取得できませんでした (exit: {})",
            output.status
        );
    }
    let path = String::from_utf8(output.stdout).context("site-packages path is not utf-8")?;
    let path = path.trim();
    if path.is_empty() {
        bail!("ダウンロードした Python が空の site-packages path を返しました");
    }
    Ok(PathBuf::from(path))
}

/// preinstall: wheel を取得し、対象 site-packages に展開する。
pub fn preinstall_into_bundle(cfg: &BuildConfig, python_dir: &Path, os: TargetOs) -> Result<()> {
    let reqs = crate::wheels::collect_requirements(cfg)?;
    if reqs.is_empty() {
        tracing::info!("依存指定なし。preinstall をスキップ");
        return Ok(());
    }

    let site = site_packages_path(python_dir, os)?;
    std::fs::create_dir_all(&site)?;

    // ダウンロードした Python 自身の pip を使う。ホスト側 Python / pip は使用しない。
    // `.pyc` はビルド機の絶対パスが焼き付くのを避けるため生成しない。
    let mut cmd = crate::wheels::bundled_pip_command(python_dir, os)?;
    cmd.arg("install");
    cmd.args(["--target", site.to_str().context("non-utf8 path")?]);
    cmd.arg("--no-compile");
    cmd.arg("--upgrade");
    cmd.arg("--only-binary=:all:");
    for r in &reqs {
        cmd.arg(r);
    }

    tracing::info!("site-packages へインストール: {}", site.display());
    let status = cmd.status().context("pip install の起動に失敗")?;
    if !status.success() {
        bail!(
            "pip install が失敗 (exit: {status}). \
             ダウンロードした Python で実行できる対象向け wheel が無いパッケージが含まれていないか確認してください"
        );
    }
    Ok(())
}
