use super::*;
use crate::EntryKind;
use std::{fs, io::Write};
use zip::write::SimpleFileOptions;

fn archive(path: &Path, files: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, bytes) in files {
        if name.ends_with('/') {
            zip.add_directory(*name, SimpleFileOptions::default())
                .unwrap();
        } else {
            zip.start_file(
                *name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
            )
            .unwrap();
            zip.write_all(bytes).unwrap();
        }
    }
    zip.finish().unwrap();
}
async fn fixture(path: &Path, cache: &Path) -> Worker {
    let source = Source::new(path).unwrap();
    let pool = index::open(cache, &source).await.unwrap();
    let mut worker = Worker {
        source,
        pool,
        archive: None,
        root: cache.to_owned(),
    };
    index::build(&mut worker).await.unwrap();
    worker
}
fn node(entry: &DirectoryEntry) -> i64 {
    paths::locate(Path::new(&entry.path)).unwrap().unwrap().node
}

#[tokio::test]
async fn directory_index_is_lazy_paged_case_sensitive_and_reused_without_extraction() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("evidence.zip");
    let cache = folder.path().join("cache");
    archive(
        &path,
        &[
            ("implicit/deep/A.txt", b"Alpha"),
            ("implicit/deep/a.txt", b"lower"),
            ("empty/", b""),
            ("root.txt", b"root"),
            ("implicit\\deep\\A.txt", b"alternate separator"),
        ],
    );
    let mut worker = fixture(&path, &cache).await;
    assert!(worker.archive.is_none());
    assert!(!cache.join("members").exists());
    let first = index::page(&worker, 0, 0, 2).await.unwrap();
    assert_eq!(first.total_count, 3);
    assert!(first.has_next_page);
    assert!(first
        .entries
        .iter()
        .all(|e| matches!(e.kind, EntryKind::Directory)));
    let implicit = first.entries.iter().find(|e| e.name == "implicit").unwrap();
    let deep = index::page(&worker, node(implicit), 0, 1000).await.unwrap();
    let files = index::page(&worker, node(&deep.entries[0]), 0, 1000)
        .await
        .unwrap();
    assert_eq!(files.entries.len(), 3);
    assert_ne!(files.entries[0].path, files.entries[1].path);
    assert!(files.entries.iter().any(|e| e.name == "a.txt"));
    assert!(files.entries[0]
        .display_path
        .as_ref()
        .unwrap()
        .contains("evidence.zip!/"));
    sqlx::raw_sql("CREATE TRIGGER reject_rebuild BEFORE DELETE ON nodes BEGIN SELECT RAISE(FAIL,'index rebuilt'); END;").execute(&worker.pool).await.unwrap();
    index::build(&mut worker).await.unwrap();
    worker.pool.close().await;
    let mut reopened = fixture(&path, &cache).await;
    index::build(&mut reopened).await.unwrap();
    assert_eq!(
        index::page(&reopened, 0, 2, 2).await.unwrap().entries[0].name,
        "root.txt"
    );
    reopened.pool.close().await;
}

#[tokio::test]
async fn large_folders_have_complete_nonoverlapping_pages() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("many.zip");
    let names: Vec<_> = (0..1205).map(|n| format!("data/{n:04}.txt")).collect();
    let files: Vec<_> = names
        .iter()
        .map(|name| (name.as_str(), b"sample".as_slice()))
        .collect();
    archive(&path, &files);
    let worker = fixture(&path, &folder.path().join("cache")).await;
    let root = index::page(&worker, 0, 0, 1000).await.unwrap();
    let id = node(&root.entries[0]);
    let first = index::page(&worker, id, 0, 1000).await.unwrap();
    let second = index::page(&worker, id, 1000, 1000).await.unwrap();
    assert_eq!(
        (
            first.entries.len(),
            second.entries.len(),
            second.total_count
        ),
        (1000, 205, 1205)
    );
    assert!(first.has_next_page);
    assert!(!second.has_next_page);
    assert_eq!(second.entries[0].name, "1000.txt");
    assert_eq!(second.entries.last().unwrap().name, "1204.txt");
    worker.pool.close().await;
}

#[tokio::test]
async fn selected_members_are_staged_safely_with_companions_and_source_changes_are_rejected() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("source.zip");
    let cache = folder.path().join("cache");
    archive(
        &path,
        &[
            ("db/main.db", b"database"),
            ("db/main.db-wal", b"wal"),
            ("db/unrelated.txt", b"unrelated"),
            ("../escape.txt", b"evidence"),
            ("CON.txt", b"reserved"),
        ],
    );
    let mut worker = fixture(&path, &cache).await;
    let root = index::page(&worker, 0, 0, 1000).await.unwrap();
    let db = root.entries.iter().find(|e| e.name == "db").unwrap();
    let members = index::page(&worker, node(db), 0, 1000).await.unwrap();
    let main = members
        .entries
        .iter()
        .find(|e| e.name == "main.db")
        .unwrap();
    assert_eq!(
        reading::prefix(&mut worker, node(main), 4).await.unwrap(),
        b"data"
    );
    assert!(!cache.join("members").exists());
    let stop = AtomicBool::new(false);
    let local = reading::extract(&mut worker, node(main), &stop)
        .await
        .unwrap();
    assert_eq!(fs::read(&local).unwrap(), b"database");
    assert_eq!(
        fs::read(local.with_file_name("member-main.db-wal")).unwrap(),
        b"wal"
    );
    assert!(!local.with_file_name("member-unrelated.txt").exists());
    let traversal = root.entries.iter().find(|e| e.name == "..").unwrap();
    let escape = index::page(&worker, node(traversal), 0, 1000)
        .await
        .unwrap();
    let escaped = reading::extract(&mut worker, node(&escape.entries[0]), &stop)
        .await
        .unwrap();
    assert!(escaped.starts_with(&cache));
    assert!(!folder.path().join("escape.txt").exists());
    let reserved = root.entries.iter().find(|e| e.name == "CON.txt").unwrap();
    assert!(
        reading::extract(&mut worker, node(reserved), &AtomicBool::new(true))
            .await
            .unwrap_err()
            .contains("cancelled")
    );
    let original_uri = main.path.clone();
    archive(&path, &[("changed.txt", b"different content and length")]);
    assert!(paths::locate(Path::new(&original_uri)).is_err());
    worker.pool.close().await;
}

#[test]
fn virtual_members_integrate_with_directory_listing_and_previews_without_bulk_extraction() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.zip");
    initialize(folder.path().join("working"));
    archive(
        &path,
        &[
            ("notes/message.txt", b"hello from zip"),
            ("notes/other.txt", b"not extracted"),
        ],
    );
    let source_before = fs::read(&path).unwrap();
    let root = crate::list_directory_entries_impl(path.to_string_lossy().into_owned()).unwrap();
    let notes = crate::list_directory_entries_impl(root[0].path.clone()).unwrap();
    let message = notes.iter().find(|e| e.name == "message.txt").unwrap();
    assert_eq!(
        crate::evidence::read_prefix(Path::new(&message.path), 5).unwrap(),
        b"hello"
    );
    let local =
        crate::evidence::ensure_family(Path::new(&message.path), &AtomicBool::new(false)).unwrap();
    assert_eq!(fs::read(local).unwrap(), b"hello from zip");
    assert_eq!(
        crate::describe_paths_impl(vec![message.path.clone()]).unwrap()[0].name,
        "message.txt"
    );
    assert_eq!(fs::read(&path).unwrap(), source_before);
    let readers: Vec<_> = (0..3)
        .map(|number| {
            let sibling = folder.path().join(format!("parallel-{number}.zip"));
            archive(&sibling, &[("test.txt", b"content")]);
            std::thread::spawn(move || {
                let page = page(&sibling, 0, 1000).unwrap();
                assert_eq!(page.entries[0].name, "test.txt");
            })
        })
        .collect();
    for reader in readers {
        reader.join().unwrap();
    }
    for input in [
        "zip://😃/x/0/name",
        "zip://ff/x/0/name",
        "zip://00/x/0/name",
    ] {
        assert!(paths::locate(Path::new(input)).is_err());
    }
    WORKERS
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .clear();
    std::thread::sleep(Duration::from_millis(100));
}

#[tokio::test]
async fn flat_inventory_reuses_the_tree_and_preserves_companion_members() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("files.zip");
    archive(
        &path,
        &[
            ("db/main", b"db"),
            ("db/main-wal", b"wal"),
            ("other/main-wal", b"wrong"),
        ],
    );
    let worker = fixture(&path, &folder.path().join("cache")).await;
    let files = index::inventory(&worker, 0).await.unwrap();
    assert_eq!(files.len(), 3);
    let main = files.iter().find(|f| f.name == "main").unwrap();
    let companions = index::companions(&worker, node(main)).await.unwrap();
    assert_eq!(companions.len(), 1);
    assert_eq!(
        companions[0]
            .display_path
            .as_ref()
            .unwrap()
            .split("!/")
            .last(),
        Some("db/main-wal")
    );
    assert!(!folder.path().join("db").exists());
}
