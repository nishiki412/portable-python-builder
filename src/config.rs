//! ビルド設定（ppb.toml）のスキーマ定義とロード／検証処理。
//!
//! TOML を Serde でデシリアライズし、`BuildConfig::validate` で
//! 早期に異常値を弾く。バリデーションが通った後の値は他モジュールから
//! 「正しい」前提で扱える。

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// `ppb init` で書き出すサンプル設定。コメントは利用者向け（日本語）。
pub const SAMPLE_TOML: &str = r#"# Portable Python Builder 設定ファイル

[bundle]
# 出力ディレクトリ名・zip 名のベースになる
name = "myapp-python"
# 成果物（展開済みディレクトリと zip）の出力先
output_dir = "./dist"

[python]
# CPython のバージョン。X.Y.Z 形式で指定する
version = "3.12.7"
# 配布先の target triple。サポート対象:
#   x86_64-pc-windows-msvc
#   x86_64-unknown-linux-gnu
#   aarch64-unknown-linux-gnu
#   x86_64-apple-darwin
#   aarch64-apple-darwin
# Advanced: freethreaded は末尾に -freethreaded を付ける
#   x86_64-unknown-linux-gnu-freethreaded
target = "x86_64-pc-windows-msvc"
# python-build-standalone のリリースタグ（YYYYMMDD）でピン留めする場合に指定
# 空文字列なら最新リリースを自動取得
release_tag = ""

[dependencies]
# "preinstall" : wheel を site-packages に展開（配布先で即起動可能）
# "wheelhouse" : wheels/ ディレクトリに wheel を集める（配布先で pip install）
mode = "preinstall"
requirements = [
    # "requests==2.32.3",
    # "numpy==2.0.0",
]
# requirements_file = "requirements.txt"

[wrapper]
# 生成するランチャの名前（拡張子なし。Windows は .bat、Unix は実行可能 sh）
name = "python"
# 任意: REPL ではなく特定スクリプトを起動したい場合のパス（バンドルルートからの相対）
# entry_script = "app/main.py"

[archive]
# "zip" : zip 化する / "none" : 展開済みディレクトリのみ残す
format = "zip"
"#;

/// `ppb.toml` 全体のスキーマ。
#[derive(Debug, Deserialize, Serialize)]
pub struct BuildConfig {
    pub bundle: BundleSection,
    pub python: PythonSection,
    pub dependencies: DependenciesSection,
    #[serde(default)]
    pub wrapper: WrapperSection,
    #[serde(default)]
    pub archive: ArchiveSection,
}

/// 成果物のメタ情報（出力名と出力先）。
#[derive(Debug, Deserialize, Serialize)]
pub struct BundleSection {
    pub name: String,
    pub output_dir: PathBuf,
}

/// 配布先 Python に関する設定。
#[derive(Debug, Deserialize, Serialize)]
pub struct PythonSection {
    /// CPython バージョン（X.Y.Z）
    pub version: String,
    /// 配布先プラットフォームを示す Rust 風 target triple
    pub target: String,
    /// PBS リリースタグ（空なら latest を解決）
    #[serde(default)]
    pub release_tag: String,
}

/// 同梱する Python 依存ライブラリの設定。
#[derive(Debug, Deserialize, Serialize)]
pub struct DependenciesSection {
    #[serde(default = "default_mode")]
    pub mode: DependencyMode,
    /// インラインで指定する requirements 文字列
    #[serde(default)]
    pub requirements: Vec<String>,
    /// 外部 requirements ファイルへのパス（任意）
    #[serde(default)]
    pub requirements_file: Option<PathBuf>,
}

fn default_mode() -> DependencyMode {
    DependencyMode::Preinstall
}

/// 依存の同梱方式。
///   - Preinstall: site-packages に展開（配布先で即実行）
///   - Wheelhouse: wheel ファイルを別ディレクトリに集める（配布先で pip install）
#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DependencyMode {
    Preinstall,
    Wheelhouse,
}

/// 起動用ラッパースクリプトの設定。
#[derive(Debug, Deserialize, Serialize, Default)]
pub struct WrapperSection {
    #[serde(default = "default_wrapper_name")]
    pub name: String,
    /// 指定された場合、ランチャは REPL ではなくこのスクリプトを起動する
    #[serde(default)]
    pub entry_script: Option<String>,
}

fn default_wrapper_name() -> String {
    "python".into()
}

/// アーカイブ化に関する設定。
#[derive(Debug, Deserialize, Serialize)]
pub struct ArchiveSection {
    #[serde(default = "default_archive_format")]
    pub format: ArchiveFormat,
}

impl Default for ArchiveSection {
    fn default() -> Self {
        Self {
            format: default_archive_format(),
        }
    }
}

fn default_archive_format() -> ArchiveFormat {
    ArchiveFormat::Zip
}

/// アーカイブ形式。現状は zip のみサポート。
#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ArchiveFormat {
    Zip,
    None,
}

impl BuildConfig {
    /// TOML ファイルを読み込みデシリアライズする。
    pub fn load(path: &Path) -> Result<Self> {
        let s = std::fs::read_to_string(path)
            .with_context(|| format!("読み込み失敗: {}", path.display()))?;
        let cfg: Self = toml::from_str(&s).context("TOML のパースに失敗")?;
        Ok(cfg)
    }

    /// 設定値の早期検証。ここを通った後の値は他モジュールで「正しい」前提で扱う。
    pub fn validate(&self) -> Result<()> {
        if self.bundle.name.is_empty() {
            bail!("bundle.name は空にできません");
        }
        if !is_supported_target(&self.python.target) {
            bail!(
                "サポート外の python.target: {} (有効値: x86_64-pc-windows-msvc, \
                 x86_64-unknown-linux-gnu, aarch64-unknown-linux-gnu, \
                 x86_64-apple-darwin, aarch64-apple-darwin, または各 target の -freethreaded)",
                self.python.target
            );
        }
        // PBS が公開しているのは X.Y.Z 形式のみ。3 要素 + すべて整数を要求する。
        let parts: Vec<&str> = self.python.version.split('.').collect();
        if parts.len() != 3 || parts.iter().any(|p| p.parse::<u32>().is_err()) {
            bail!(
                "python.version は X.Y.Z 形式である必要があります: {}",
                self.python.version
            );
        }
        Ok(())
    }

    /// target triple から OS 種別を判定する。site-packages レイアウトや
    /// ランチャ生成の分岐に使う。
    pub fn target_os(&self) -> TargetOs {
        if self.python.target.contains("windows") {
            TargetOs::Windows
        } else if self.python.target.contains("apple") || self.python.target.contains("darwin") {
            TargetOs::Macos
        } else {
            TargetOs::Linux
        }
    }
}

/// 配布先 OS 種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetOs {
    Windows,
    Linux,
    Macos,
}

/// 現状のサポート対象 target triple。PBS install_only ビルドが提供している
/// 主要プラットフォームに合わせている。
fn is_supported_target(t: &str) -> bool {
    let base = t.strip_suffix("-freethreaded").unwrap_or(t);
    matches!(
        base,
        "x86_64-pc-windows-msvc"
            | "x86_64-unknown-linux-gnu"
            | "aarch64-unknown-linux-gnu"
            | "x86_64-apple-darwin"
            | "aarch64-apple-darwin"
    )
}
