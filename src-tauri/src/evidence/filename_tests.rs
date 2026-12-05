use super::*;
use sha2::{Digest, Sha256};

fn control() -> Control {
    Control {
        cancelled: Arc::new(AtomicBool::new(false)),
        app: None,
        id: "filename-test".into(),
        last: Instant::now(),
    }
}
fn request(case: &Path, image: &Path) -> ImportRequest {
    ImportRequest {
        case_folder_path: case.to_string_lossy().into_owned(),
        datasource_id: "filename-test".into(),
        source_type: "diskImage".into(),
        paths: vec![image.to_string_lossy().into_owned()],
        partition: None,
    }
}

#[test]
fn foreign_names_import_browse_and_extract_without_changing_evidence() {
    let source = tempfile::tempdir().unwrap();
    let case = tempfile::tempdir().unwrap();
    fs::create_dir(source.path().join("folder")).unwrap();
    let aliases = [
        ("database", "AUX.db"),
        ("journal", "AUX.db-wal"),
        ("upper", "Case.txt"),
        ("lower", "case.txt"),
        ("percent", "AA%3ABB.json"),
        ("dot", ".policy.db."),
        ("invalid", "raw�.txt"),
    ];
    for (host, _) in aliases {
        fs::write(source.path().join("folder").join(host), host.as_bytes()).unwrap();
    }
    let image = case.path().join("foreign.inodex");
    inodex::acquisition::acquire(source.path(), &image, limits()).unwrap();
    // Build a foreign-filesystem fixture from a captured tree. Only this tiny
    // synthetic image is modified; file content offsets and hashes stay intact.
    let mut bytes = fs::read(&image).unwrap();
    let at = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
    let mut manifest: serde_json::Value = serde_json::from_slice(&bytes[at..]).unwrap();
    for record in manifest["entries"].as_array_mut().unwrap() {
        for child in record["children"].as_array_mut().unwrap() {
            let name = child["name"].as_str().unwrap();
            let mapped = if name == "folder" {
                Some("devices:one.")
            } else {
                aliases
                    .iter()
                    .find(|(host, _)| *host == name)
                    .map(|(_, original)| *original)
            };
            if let Some(name) = mapped {
                child["name"] = name.into();
                child["raw_name"] = serde_json::json!(if name == "raw�.txt" {
                    b"raw\xff.txt".to_vec()
                } else {
                    name.as_bytes().to_vec()
                });
            }
        }
    }
    let json = serde_json::to_vec(&manifest).unwrap();
    bytes.truncate(at);
    bytes[16..24].copy_from_slice(&(json.len() as u64).to_le_bytes());
    bytes[24..56].copy_from_slice(&Sha256::digest(&json));
    bytes.extend(json);
    fs::write(&image, &bytes).unwrap();
    let expected_hash = Sha256::digest(&bytes);
    let result = import(request(case.path(), &image), &mut control()).unwrap();
    assert_eq!(result.files, 7);
    assert!(result
        .warnings
        .iter()
        .any(|w| w.contains("working-copy aliases")));
    let entries = indexed_entries(Path::new(&result.paths[0]), true)
        .unwrap()
        .unwrap();
    for entry in entries.iter().filter(|e| e.metadata.kind == FileKind::File) {
        let local = entry.local_path.as_ref().unwrap();
        assert!(!local.exists(), "import must remain metadata-only");
        validate_name(local.file_name().unwrap().to_str().unwrap()).unwrap();
        let shown = crate::build_directory_entry(local).unwrap();
        assert_eq!(shown.name, entry.evidence_path.rsplit('/').next().unwrap());
    }
    let database = entries
        .iter()
        .find(|e| e.evidence_path.ends_with("/AUX.db"))
        .unwrap()
        .local_path
        .as_ref()
        .unwrap();
    ensure_family(database, &AtomicBool::new(false)).unwrap();
    assert_eq!(fs::read(database).unwrap(), b"database");
    assert_eq!(
        fs::read(format!("{}-wal", database.display())).unwrap(),
        b"journal"
    );
    for (host, name) in aliases
        .iter()
        .filter(|(host, _)| !matches!(*host, "database" | "journal"))
    {
        let file = entries
            .iter()
            .find(|e| e.evidence_path.ends_with(&format!("/{name}")))
            .unwrap();
        assert_eq!(
            fs::read(
                ensure_local(file.local_path.as_ref().unwrap(), &AtomicBool::new(false)).unwrap()
            )
            .unwrap(),
            host.as_bytes()
        );
    }
    assert_eq!(Sha256::digest(fs::read(image).unwrap()), expected_hash);
}

#[test]
#[ignore = "requires CULTIVATOR_FILENAME_IMAGE real disk image"]
fn real_disk_names_import_and_read_through_safe_aliases() {
    let image = PathBuf::from(std::env::var("CULTIVATOR_FILENAME_IMAGE").unwrap());
    let case = tempfile::tempdir().unwrap();
    let result = import(request(case.path(), &image), &mut control()).unwrap();
    let mut aliases = 0;
    for root in &result.paths {
        for entry in indexed_entries(Path::new(root), true).unwrap().unwrap() {
            if entry.metadata.kind != FileKind::File {
                continue;
            }
            let local = entry.local_path.as_ref().unwrap();
            if local.file_name().unwrap().to_string_lossy()
                == entry.evidence_path.rsplit('/').next().unwrap()
            {
                continue;
            }
            aliases += 1;
            assert!(!local.exists());
            let prefix = read_prefix(local, 4096).unwrap();
            if entry.metadata.size < 32 * 1024 * 1024 {
                let extracted = ensure_local(local, &AtomicBool::new(false)).unwrap();
                let bytes = fs::read(extracted).unwrap();
                assert_eq!(bytes.len() as u64, entry.metadata.size);
                assert_eq!(&bytes[..prefix.len()], prefix);
            }
        }
    }
    assert!(aliases > 0);
    eprintln!(
        "Imported {} partitions, {} files; verified {aliases} aliased files. Warnings: {:?}",
        result.paths.len(),
        result.files,
        result.warnings
    );
}
