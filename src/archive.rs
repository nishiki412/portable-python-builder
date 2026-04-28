//! 成果物の zip 化。
//!
//! Unix のパーミッション（実行可能ビット）を保持して書き出す。
//! 配布先が Windows でもフォルダ構造はそのまま展開できる。

use anyhow::{Context, Result};
use std::io::{Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;

pub fn zip_dir(src: &Path, dest: &Path) -> Result<()> {
    if dest.exists() {
        std::fs::remove_file(dest).ok();
    }
    let file = std::fs::File::create(dest)
        .with_context(|| format!("zip 作成: {}", dest.display()))?;
    let mut zip = zip::ZipWriter::new(file);

    let base = src
        .parent()
        .unwrap_or_else(|| Path::new(""));
    walk(src, base, &mut zip)?;

    zip.finish()?;
    Ok(())
}

fn walk(
    dir: &Path,
    base: &Path,
    zip: &mut zip::ZipWriter<std::fs::File>,
) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let rel = path
            .strip_prefix(base)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let meta = entry.metadata()?;

        // Unix 実行可能ビットを引き継ぐ。Windows では permissions が無視される。
        #[cfg(unix)]
        let mode: u32 = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode()
        };
        #[cfg(not(unix))]
        let mode: u32 = 0o644;

        if meta.is_dir() {
            zip.add_directory(format!("{rel}/"), SimpleFileOptions::default())?;
            walk(&path, base, zip)?;
        } else {
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .unix_permissions(mode);
            zip.start_file(rel, opts)?;
            let mut f = std::fs::File::open(&path)?;
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)?;
            zip.write_all(&buf)?;
        }
    }
    Ok(())
}
