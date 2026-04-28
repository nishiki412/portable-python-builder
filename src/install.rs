//! preinstall モード: wheel を site-packages に展開する。
//!
//! クロスプラットフォームビルドを行うため、配布先 Python 本体は実行できない。
//! そこで wheel を `pip install --target` でホスト側 Python から展開する。
//! wheel は単なる zip + メタデータなので、対象 OS 向け wheel をホスト側で
//! 展開しても site-packages として正しく機能する。
//!
//! 補足: PBS install_only バンドルには pip / ensurepip が同梱されているため、
//! 配布先でユーザーが追加パッケージを後入れすることも可能。
//! ppb はあくまで「初期同梱」のための仕組み。

use anyhow::{Context, Result, bail};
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

    // pip install --target を直接使う方式。
    // - クロスビルドのため `--platform` / `--python-version` / `--only-binary=:all:` 必須
    // - `.pyc` はホスト側で生成しない（配布先の絶対パスが焼き付くと問題になる）
    let mut cmd = crate::wheels::pip_command()?;
    cmd.arg("install");
    cmd.args(["--target", site.to_str().context("non-utf8 path")?]);
    cmd.arg("--no-compile");
    cmd.arg("--upgrade");
    crate::wheels::add_resolve_args(&mut cmd, cfg)?;
    for r in &reqs {
        cmd.arg(r);
    }

    tracing::info!("site-packages へインストール: {}", site.display());
    let status = cmd.status().context("pip install の起動に失敗")?;
    if !status.success() {
        bail!(
            "pip install が失敗 (exit: {status}). \
             対象プラットフォーム向け wheel が無いパッケージが含まれていないか確認してください"
        );
    }
    Ok(())
}
