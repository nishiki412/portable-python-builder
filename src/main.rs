//! ppb: 社内 PC 向けポータブル Python バンドルビルダー。
//!
//! ビルド側 PC で対象 OS / Python バージョン / 必要ライブラリを指定し、
//! 配布先で展開するだけで動作する zip を生成する。
//! 基盤は astral-sh/python-build-standalone の install_only ビルド。

mod archive;
mod cli;
mod config;
mod i18n;
mod install;
mod pbs;
mod wheels;
mod wizard;
mod wrapper;

use anyhow::Result;
use clap::Parser;

fn main() -> Result<()> {
    // RUST_LOG が未指定なら info レベルでログ出力する。
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let args = cli::Cli::parse();
    cli::run(args)
}
