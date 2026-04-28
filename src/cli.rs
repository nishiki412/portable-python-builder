//! CLI 定義とコマンドディスパッチ。
//!
//! サブコマンド構成:
//!   - `init`          : サンプル ppb.toml を生成（雛形）
//!   - `build`         : 設定ファイルからポータブル Python バンドルを生成
//!   - `list-releases` : python-build-standalone の最近のリリースを表示

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

use crate::config::BuildConfig;

#[derive(Parser, Debug)]
#[command(name = "ppb", version, about = "Portable Python bundle builder")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// サンプル ppb.toml をカレントディレクトリに生成する。
    Init {
        #[arg(short, long, default_value = "ppb.toml")]
        output: PathBuf,
    },
    /// 設定ファイルからポータブル Python バンドルを構築する。
    Build {
        #[arg(short, long, default_value = "ppb.toml")]
        config: PathBuf,
        /// キャッシュを無視して PBS を再ダウンロードする。
        #[arg(long)]
        no_cache: bool,
    },
    /// python-build-standalone の最近のリリースを一覧表示する。
    ListReleases {
        #[arg(long, default_value_t = 5)]
        limit: usize,
    },
}

/// CLI 引数を受け取り、対応するサブコマンドを呼び出す。
pub fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Init { output } => cmd_init(output),
        Command::Build { config, no_cache } => cmd_build(config, no_cache),
        Command::ListReleases { limit } => cmd_list_releases(limit),
    }
}

/// `init`: サンプル設定ファイルを書き出す。既存ファイルは保護のため上書きしない。
fn cmd_init(output: PathBuf) -> Result<()> {
    if output.exists() {
        anyhow::bail!("{} は既に存在します", output.display());
    }
    std::fs::write(&output, crate::config::SAMPLE_TOML)
        .with_context(|| format!("サンプルの書き出しに失敗: {}", output.display()))?;
    tracing::info!("サンプル設定を書き出しました: {}", output.display());
    Ok(())
}

/// `build`: 設定をロード・検証し、tokio ランタイム上でビルドを走らせる。
/// reqwest の非同期 IO を扱うので multi-thread runtime を使う。
fn cmd_build(config_path: PathBuf, no_cache: bool) -> Result<()> {
    let cfg = BuildConfig::load(&config_path)
        .with_context(|| format!("設定ファイルの読込に失敗: {}", config_path.display()))?;
    cfg.validate()?;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(crate::pbs::build_bundle(cfg, no_cache))
}

/// `list-releases`: GitHub API を 1 回だけ叩く軽量処理なので current_thread で十分。
fn cmd_list_releases(limit: usize) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(crate::pbs::list_recent_releases(limit))
}
