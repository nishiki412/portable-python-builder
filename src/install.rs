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

use crate::config::{BuildConfig, TargetOs};

/// 配布先 OS / Python バージョンに対応する site-packages ディレクトリ。
/// PBS install_only レイアウトに準拠:
///   - Windows: python/Lib/site-packages
///   - Unix系:  python/lib/python{X}.{Y}/site-packages
pub fn site_packages_path(python_dir: &Path, os: TargetOs, version: &str) -> Result<PathBuf> {
    let (x, y) = crate::wheels::python_xy(version)?;
    Ok(match os {
        TargetOs::Windows => python_dir.join("Lib").join("site-packages"),
        TargetOs::Linux | TargetOs::Macos => python_dir
            .join("lib")
            .join(format!("python{x}.{y}"))
            .join("site-packages"),
    })
}

/// preinstall: wheel を取得し、対象 site-packages に展開する。
pub fn preinstall_into_bundle(cfg: &BuildConfig, python_dir: &Path, os: TargetOs) -> Result<()> {
    let reqs = crate::wheels::collect_requirements(cfg)?;
    if reqs.is_empty() {
        tracing::info!("依存指定なし。preinstall をスキップ");
        return Ok(());
    }

    let site = site_packages_path(python_dir, os, &cfg.python.version)?;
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
