//! Bounded, path-checked backup archives compatible with NetMount's three data entries.
use crate::config::{Paths, export_profile};
use anyhow::{Context, Result, ensure};
use std::{fs, io::Read, path::Path};

pub fn export_zip(paths: &Paths, destination: &Path) -> Result<()> {
    let stage = tempfile::tempdir()?;
    export_profile(paths, stage.path())?;
    let parent = destination.parent().context("导出路径缺少父目录")?;
    let mut out = tempfile::NamedTempFile::new_in(parent)?;
    {
        let mut zip = zip::ZipWriter::new(out.as_file_mut());
        add_files(&mut zip, stage.path(), stage.path())?;
        zip.finish()?;
    }
    out.as_file().sync_all()?;
    out.persist(destination).map_err(|e| e.error)?;
    Ok(())
}

fn add_files(zip: &mut zip::ZipWriter<&mut fs::File>, root: &Path, path: &Path) -> Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            add_files(zip, root, &path)?;
        } else {
            let name = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            zip.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )?;
            std::io::copy(&mut fs::File::open(path)?, zip)?;
        }
    }
    Ok(())
}

pub fn unpack_zip(source: &Path, destination: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(fs::File::open(source)?)?;
    ensure!(archive.len() <= 10000, "备份文件过多");
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let path = entry.enclosed_name().context("备份包含目录外路径")?;
        ensure!(
            !entry.name().contains('\\') && !entry.name().contains(':'),
            "备份包含无效路径"
        );
        ensure!(
            entry
                .unix_mode()
                .is_none_or(|mode| mode & 0o170000 != 0o120000),
            "备份不能包含符号链接"
        );
        let first = path
            .components()
            .next()
            .context("备份路径为空")?
            .as_os_str();
        ensure!(
            ["config.json", "rclone.conf", "openlist"]
                .iter()
                .any(|name| first == *name),
            "备份包含未支持的条目"
        );
        total = total.checked_add(entry.size()).context("备份大小无效")?;
        ensure!(total <= 1024 * 1024 * 1024, "备份超过 1 GB");
        let target = destination.join(path);
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
        } else {
            fs::create_dir_all(target.parent().context("无效路径")?)?;
            let mut out = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(target)?;
            std::io::copy(&mut entry, &mut out)?;
        }
    }
    ensure!(
        destination.join("config.json").is_file(),
        "备份缺少 config.json"
    );
    Ok(())
}

pub fn diagnostics(
    paths: &Paths,
    config: &crate::config::Config,
    destination: &Path,
) -> Result<()> {
    let mut result = serde_json::json!({"product":"FreeDrive","version":env!("CARGO_PKG_VERSION"),"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"mounts":config.mount.lists.len(),"tasks":config.task.len(),"logs":{}});
    for name in ["rclone", "openlist"] {
        let path = paths.logs(config).join(format!("{name}.log"));
        if path.is_file() {
            let mut file = fs::File::open(path)?;
            use std::io::{Seek, SeekFrom};
            let size = file.metadata()?.len();
            file.seek(SeekFrom::Start(size.saturating_sub(65536)))?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            let mut text = String::from_utf8_lossy(&bytes).to_string();
            for secret in [
                &config.framework.rclone.password,
                &config.framework.openlist.password,
            ] {
                if !secret.is_empty() {
                    text = text.replace(secret, "[redacted]");
                }
            }
            // Keep diagnostic lines without authorization, token or password material.
            text = text
                .lines()
                .map(|line| {
                    let lower = line.to_lowercase();
                    if ["password", "token", "authorization", "secret", "access_key"]
                        .iter()
                        .any(|key| lower.contains(key))
                    {
                        "[sensitive log line redacted]"
                    } else {
                        line
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            result["logs"][name] = serde_json::json!(text);
        }
    }
    crate::config::write_json(destination, &result)
}
