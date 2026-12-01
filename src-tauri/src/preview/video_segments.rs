//! Snapchat cache ranges are contiguous pieces of a single media object.
//! Reassemble only verified, gap-free ranges into a separate disposable preview.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

fn range(name: &str, prefix: &str) -> Option<(u64, u64)> {
    let (start, end) = name.strip_prefix(prefix)?.split_once('-')?;
    let start = start.parse().ok()?;
    let end = end.parse().ok()?;
    (end > start).then_some((start, end))
}

pub fn assemble_zip(
    path: &Path,
    archive_path: &Path,
    member: &str,
    cache: &Path,
) -> Result<Option<(PathBuf, Vec<String>)>, String> {
    let Some(base) = member.strip_suffix("_PREFETCH") else {
        return Ok(None);
    };
    let prefix = format!("{base}_");
    let mut archive = zip::ZipArchive::new(File::open(archive_path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut parts = Vec::new();
    // Use central-directory names; opening every ZIP member would cause many
    // unnecessary seeks in large forensic archives.
    let candidates: Vec<_> = archive
        .file_names()
        .filter_map(|name| range(name, &prefix).map(|(start, end)| (start, end, name.to_owned())))
        .take(257)
        .collect();
    for (start, end, name) in candidates {
        let entry = archive.by_name(&name).map_err(|e| e.to_string())?;
        if entry.size() != end - start {
            return Err("Cached video range length does not match its filename".into());
        }
        parts.push((start, end, name));
        if parts.len() > 256 {
            return Err("Too many cached video segments".into());
        }
    }
    if parts.is_empty() {
        return Ok(None);
    }
    parts.sort_by_key(|part| part.0);
    let mut expected = fs::metadata(path).map_err(|e| e.to_string())?.len();
    for (start, end, _) in &parts {
        if *start != expected {
            return Err("Cached video ranges contain a gap or overlap; only the original partial video is available".into());
        }
        expected = *end;
    }
    // Confirm the metadata refers to exactly this prefetch file before combining evidence.
    let mut source = File::open(path).map_err(|e| e.to_string())?;
    let mut original = archive.by_name(member).map_err(|e| e.to_string())?;
    if original.size() != source.metadata().map_err(|e| e.to_string())?.len() {
        return Err("Archive prefetch does not match the selected file".into());
    }
    let mut hash = Sha256::new();
    let mut local = [0; 65536];
    let mut zipped = [0; 65536];
    loop {
        let count = source.read(&mut local).map_err(|e| e.to_string())?;
        if count == 0 {
            break;
        }
        original
            .read_exact(&mut zipped[..count])
            .map_err(|e| e.to_string())?;
        if local[..count] != zipped[..count] {
            return Err("Archive prefetch does not match the selected file".into());
        }
        hash.update(&local[..count]);
    }
    // Reading to EOF also validates the ZIP member CRC.
    let mut extra = [0; 1];
    if original.read(&mut extra).map_err(|e| e.to_string())? != 0 {
        return Err("Archive prefetch length changed".into());
    }
    drop(original);
    hash.update(archive_path.to_string_lossy().as_bytes());
    hash.update(member.as_bytes());
    for (_, _, name) in &parts {
        let entry = archive.by_name(name).map_err(|e| e.to_string())?;
        hash.update(name.as_bytes());
        hash.update(entry.crc32().to_be_bytes());
        hash.update(entry.size().to_be_bytes());
    }
    fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    let output = cache.join(format!("{:x}.mp4", hash.finalize()));
    let names = std::iter::once(member.to_owned())
        .chain(parts.iter().map(|part| part.2.clone()))
        .collect();
    if fs::metadata(&output).is_ok_and(|info| info.len() == expected) {
        return Ok(Some((output, names)));
    }
    let temporary = cache.join(format!("{}.partial", uuid::Uuid::new_v4()));
    let mut write = || -> Result<(), String> {
        let mut target = File::create(&temporary).map_err(|e| e.to_string())?;
        io::copy(
            &mut File::open(path).map_err(|e| e.to_string())?,
            &mut target,
        )
        .map_err(|e| e.to_string())?;
        for (_, _, name) in &parts {
            let mut entry = archive.by_name(name).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut target).map_err(|e| e.to_string())?;
        }
        target.flush().map_err(|e| e.to_string())?;
        if target.metadata().map_err(|e| e.to_string())?.len() != expected {
            return Err("Reassembled video has an unexpected size".into());
        }
        drop(target);
        // The cache is derived data; never write into the evidence directory.
        fs::rename(&temporary, &output).map_err(|e| e.to_string())?;
        Ok(())
    };
    if let Err(error) = write() {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(Some((output, names)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn fixture(range: &str, bytes: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("clip_PREFETCH");
        fs::write(&source, b"prefix").unwrap();
        let archive = root.path().join("source.zip");
        let mut writer = ZipWriter::new(File::create(&archive).unwrap());
        for (name, data) in [
            ("cache/clip_PREFETCH", b"prefix".as_slice()),
            (range, bytes),
        ] {
            writer
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
        (root, source, archive)
    }

    #[test]
    fn assembles_verified_ranges_and_reuses_a_separate_preview() {
        let (root, source, archive) = fixture("cache/clip_6-10", b"tail");
        let cache = root.path().join("previews");
        let (output, parts) = assemble_zip(&source, &archive, "cache/clip_PREFETCH", &cache)
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"prefixtail");
        assert_eq!(fs::read(&source).unwrap(), b"prefix");
        assert_eq!(parts, ["cache/clip_PREFETCH", "cache/clip_6-10"]);
        assert!(output.starts_with(&cache));
        assert_eq!(
            assemble_zip(&source, &archive, "cache/clip_PREFETCH", &cache)
                .unwrap()
                .unwrap()
                .0,
            output
        );
    }

    #[test]
    fn rejects_missing_overlapping_and_mislabelled_bytes() {
        for (name, bytes) in [
            ("cache/clip_7-11", b"tail".as_slice()),
            ("cache/clip_5-9", b"tail"),
            ("cache/clip_6-12", b"tail"),
        ] {
            let (root, source, archive) = fixture(name, bytes);
            assert!(assemble_zip(
                &source,
                &archive,
                "cache/clip_PREFETCH",
                &root.path().join("previews")
            )
            .is_err());
        }
    }

    #[test]
    fn requires_matching_original_bytes_and_exact_archive_directory() {
        let (root, source, archive) = fixture("elsewhere/clip_6-10", b"tail");
        let cache = root.path().join("previews");
        assert!(
            assemble_zip(&source, &archive, "cache/clip_PREFETCH", &cache)
                .unwrap()
                .is_none()
        );
        let (root, source, archive) = fixture("cache/clip_6-10", b"tail");
        fs::write(&source, b"edited").unwrap();
        assert!(assemble_zip(
            &source,
            &archive,
            "cache/clip_PREFETCH",
            &root.path().join("previews")
        )
        .is_err());
    }
}
