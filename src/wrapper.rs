//! ラッパースクリプト生成。
//!
//! 重要なポイント:
//!   - 配布先 PC のユーザー環境変数（特に `PYTHONHOME` / `PYTHONPATH`）を
//!     必ず遮断してから自前の Python を起動する。
//!     既存 Python と混線するとモジュール解決が壊れて非常に分かりづらいバグになる。
//!   - 相対パス基準でランチャを書く。zip を任意フォルダに展開しても動くように。

use anyhow::Result;
use std::path::Path;

use crate::config::{BuildConfig, TargetOs};

pub fn generate(cfg: &BuildConfig, bundle_root: &Path, os: TargetOs) -> Result<()> {
    let name = &cfg.wrapper.name;
    let entry = cfg.wrapper.entry_script.as_deref();
    match os {
        TargetOs::Windows => write_windows(bundle_root, name, entry)?,
        TargetOs::Linux | TargetOs::Macos => write_unix(bundle_root, name, entry)?,
    }
    Ok(())
}

fn write_windows(bundle_root: &Path, name: &str, entry: Option<&str>) -> Result<()> {
    // .bat: %~dp0 はバッチ自身のあるディレクトリ（末尾に \ 付き）
    // 既存の PYTHONHOME / PYTHONPATH を空にしてからクリーンに起動する。
    let body = if let Some(script) = entry {
        format!(
            "@echo off\r\nsetlocal\r\nset \"PYTHONHOME=\"\r\nset \"PYTHONPATH=\"\r\n\
             \"%~dp0python\\python.exe\" \"%~dp0{script}\" %*\r\nendlocal\r\n",
            script = script.replace('/', "\\")
        )
    } else {
        "@echo off\r\nsetlocal\r\nset \"PYTHONHOME=\"\r\nset \"PYTHONPATH=\"\r\n\
         \"%~dp0python\\python.exe\" %*\r\nendlocal\r\n"
            .to_string()
    };
    let path = bundle_root.join(format!("{name}.bat"));
    std::fs::write(&path, body)?;
    tracing::info!("ランチャを生成: {}", path.display());
    Ok(())
}

fn write_unix(bundle_root: &Path, name: &str, entry: Option<&str>) -> Result<()> {
    // sh: スクリプト自身のディレクトリを解決してから python を起動。
    // PYTHONHOME / PYTHONPATH をクリアして既存環境と切り離す。
    let body = if let Some(script) = entry {
        format!(
            "#!/bin/sh\nset -e\nDIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\n\
             unset PYTHONHOME PYTHONPATH\n\
             exec \"$DIR/python/bin/python3\" \"$DIR/{script}\" \"$@\"\n"
        )
    } else {
        "#!/bin/sh\nset -e\nDIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\n\
         unset PYTHONHOME PYTHONPATH\n\
         exec \"$DIR/python/bin/python3\" \"$@\"\n"
            .to_string()
    };
    let path = unix_launcher_path(bundle_root, name);
    std::fs::write(&path, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perm = std::fs::metadata(&path)?.permissions();
        perm.set_mode(0o755);
        std::fs::set_permissions(&path, perm)?;
    }
    tracing::info!("ランチャを生成: {}", path.display());
    Ok(())
}

fn unix_launcher_path(bundle_root: &Path, name: &str) -> std::path::PathBuf {
    let path = bundle_root.join(name);
    if path.is_dir() {
        let fallback = bundle_root.join(format!("{name}.sh"));
        tracing::warn!(
            "ランチャ名が既存ディレクトリと衝突するため変更: {} -> {}",
            path.display(),
            fallback.display()
        );
        fallback
    } else {
        path
    }
}

#[cfg(test)]
mod tests {
    use super::unix_launcher_path;

    #[test]
    fn appends_sh_when_unix_launcher_name_collides_with_python_dir() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("python")).unwrap();

        assert_eq!(
            unix_launcher_path(tmp.path(), "python"),
            tmp.path().join("python.sh")
        );
    }
}
