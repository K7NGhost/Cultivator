//! Real, independently readable volumes, rather than partition-table-only fixtures.
use super::*;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};

const SECTOR: usize = 512;
const VOLUME_SECTORS: u32 = 2880;

fn put16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}
fn put32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}
fn put64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn fat12(marker: &[u8]) -> Vec<u8> {
    assert!(marker.len() <= SECTOR);
    let mut bytes = vec![0; VOLUME_SECTORS as usize * SECTOR];
    bytes[..3].copy_from_slice(&[0xeb, 0x3c, 0x90]);
    bytes[3..11].copy_from_slice(b"MSDOS5.0");
    put16(&mut bytes, 11, SECTOR as u16);
    bytes[13] = 1;
    put16(&mut bytes, 14, 1);
    bytes[16] = 2;
    put16(&mut bytes, 17, 224);
    put16(&mut bytes, 19, VOLUME_SECTORS as u16);
    bytes[21] = 0xf0;
    put16(&mut bytes, 22, 9);
    put16(&mut bytes, 24, 18);
    put16(&mut bytes, 26, 2);
    bytes[38] = 0x29;
    bytes[43..54].copy_from_slice(b"TEST VOLUME");
    bytes[54..62].copy_from_slice(b"FAT12   ");
    bytes[510..512].copy_from_slice(&[0x55, 0xaa]);
    for sector in [1, 10] {
        bytes[sector * SECTOR..sector * SECTOR + 5]
            .copy_from_slice(&[0xf0, 0xff, 0xff, 0xff, 0x0f]);
    }
    let entry = 19 * SECTOR;
    bytes[entry..entry + 11].copy_from_slice(b"SHARED  TXT");
    bytes[entry + 11] = 0x20;
    put16(&mut bytes, entry + 26, 2);
    put32(&mut bytes, entry + 28, marker.len() as u32);
    bytes[33 * SECTOR..33 * SECTOR + marker.len()].copy_from_slice(marker);
    bytes
}

fn mbr_entry(disk: &mut [u8], table_sector: u32, slot: usize, kind: u8, start: u32, count: u32) {
    let base = table_sector as usize * SECTOR;
    disk[base + 510..base + 512].copy_from_slice(&[0x55, 0xaa]);
    let entry = base + 446 + slot * 16;
    disk[entry + 4] = kind;
    put32(disk, entry + 8, start);
    put32(disk, entry + 12, count);
}
fn volume(disk: &mut [u8], start: u32, marker: &[u8]) {
    let offset = start as usize * SECTOR;
    disk[offset..offset + VOLUME_SECTORS as usize * SECTOR].copy_from_slice(&fat12(marker));
}

fn mbr() -> (Vec<u8>, Vec<(u32, &'static [u8])>) {
    let mut disk = vec![0; 12288 * SECTOR];
    let expected = vec![
        (1, b"primary one".as_slice()),
        (2, b"primary two".as_slice()),
    ];
    for (slot, start) in [(0, 2048), (1, 8192)] {
        mbr_entry(&mut disk, 0, slot, 1, start, VOLUME_SECTORS);
        volume(&mut disk, start, expected[slot].1);
    }
    (disk, expected)
}

fn extended() -> (Vec<u8>, Vec<(u32, &'static [u8])>) {
    let mut disk = vec![0; 18432 * SECTOR];
    mbr_entry(&mut disk, 0, 0, 1, 2048, VOLUME_SECTORS);
    mbr_entry(&mut disk, 0, 1, 0x0f, 8192, 10240);
    mbr_entry(&mut disk, 8192, 0, 1, 1, VOLUME_SECTORS);
    mbr_entry(&mut disk, 8192, 1, 0x0f, 4096, 6144);
    mbr_entry(&mut disk, 12288, 0, 1, 1, VOLUME_SECTORS);
    let expected = vec![
        (1, b"primary one".as_slice()),
        (5, b"logical five".as_slice()),
        (6, b"logical six".as_slice()),
    ];
    for (start, (_, marker)) in [2048, 8193, 12289].into_iter().zip(&expected) {
        volume(&mut disk, start, marker);
    }
    (disk, expected)
}

fn gpt() -> (Vec<u8>, Vec<(u32, &'static [u8])>) {
    let sectors = 12288;
    let mut disk = vec![0; sectors * SECTOR];
    mbr_entry(&mut disk, 0, 0, 0xee, 1, sectors as u32 - 1);
    let mut entries = vec![0; 128 * 128];
    let expected = vec![(1, b"GPT one".as_slice()), (3, b"GPT three".as_slice())];
    for (slot, start, marker) in [(0, 2048, expected[0].1), (2, 8192, expected[1].1)] {
        let entry = slot * 128;
        entries[entry..entry + 16].copy_from_slice(&[
            0xa2, 0xa0, 0xd0, 0xeb, 0xe5, 0xb9, 0x33, 0x44, 0x87, 0xc0, 0x68, 0xb6, 0xb7, 0x26,
            0x99, 0xc7,
        ]);
        entries[entry + 16] = slot as u8 + 1;
        put64(&mut entries, entry + 32, start);
        put64(&mut entries, entry + 40, start + VOLUME_SECTORS as u64 - 1);
        for (i, ch) in format!("Volume {}", slot + 1).encode_utf16().enumerate() {
            put16(&mut entries, entry + 56 + 2 * i, ch);
        }
        volume(&mut disk, start as u32, marker);
    }
    for (current, backup, array) in [(1, sectors - 1, 2), (sectors - 1, 1, sectors - 33)] {
        let base = current * SECTOR;
        let header = &mut disk[base..base + SECTOR];
        header[..8].copy_from_slice(b"EFI PART");
        put32(header, 8, 0x00010000);
        put32(header, 12, 92);
        put64(header, 24, current as u64);
        put64(header, 32, backup as u64);
        put64(header, 40, 34);
        put64(header, 48, (sectors - 34) as u64);
        header[56] = 0x42;
        put64(header, 72, array as u64);
        put32(header, 80, 128);
        put32(header, 84, 128);
        put32(header, 88, crc32fast::hash(&entries));
        let crc = crc32fast::hash(&header[..92]);
        put32(header, 16, crc);
        disk[array * SECTOR..array * SECTOR + entries.len()].copy_from_slice(&entries);
    }
    (disk, expected)
}

fn request(case: &Path, source: &Path, partition: Option<u32>) -> ImportRequest {
    ImportRequest {
        case_folder_path: case.to_string_lossy().into_owned(),
        datasource_id: "partition-test".into(),
        source_type: "diskImage".into(),
        paths: vec![source.to_string_lossy().into_owned()],
        partition,
    }
}

fn check_volumes(bytes: Vec<u8>, expected: &[(u32, &[u8])]) {
    let temp = tempfile::tempdir().unwrap();
    let image_path = temp.path().join("partitions.img");
    fs::write(&image_path, &bytes).unwrap();
    let original_hash = Sha256::digest(&bytes);

    // Exercise the actual published Inodex dependency used by Cultivator.
    let mut image = Image::open(&image_path).unwrap();
    let table = PartitionTable::read(&mut image).unwrap().unwrap();
    assert_eq!(
        table.partitions.iter().filter(|p| !p.is_container).count(),
        expected.len()
    );
    for (number, marker) in expected {
        let mut volume = table.get(*number).unwrap().volume(&mut image).unwrap();
        let mut fs = FileSystem::open(&mut volume).unwrap();
        let id = fs.resolve("/SHARED.TXT").unwrap();
        let mut content = vec![0; marker.len()];
        assert_eq!(
            fs.read_file(id, None, 0, &mut content).unwrap(),
            marker.len()
        );
        assert_eq!(&content, marker);
    }

    let case = tempfile::tempdir().unwrap();
    let result = import_for_test(request(case.path(), &image_path, None)).unwrap();
    assert_eq!(result.paths.len(), expected.len());
    assert_eq!(result.files, expected.len() as u64);
    let mut files = Vec::new();
    for (root, (number, marker)) in result.paths.iter().zip(expected) {
        assert!(root.ends_with(&format!("partition-{number}")));
        let listing = crate::list_directory_entries_impl(root.clone()).unwrap();
        assert_eq!(listing.len(), 1);
        assert_eq!(listing[0].name, "SHARED.TXT");
        let entries = indexed_entries(Path::new(root), true).unwrap().unwrap();
        let entry = entries
            .iter()
            .find(|e| e.evidence_path == "/SHARED.TXT")
            .unwrap();
        assert_eq!(entry.partition, Some(*number));
        let path = entry.local_path.clone().unwrap();
        assert!(!path.exists(), "import should only index metadata");
        files.push((path, *marker));
    }
    // Same filename, same inode, different partition: check reader cache isolation.
    std::thread::scope(|scope| {
        for (path, marker) in &files {
            scope.spawn(move || {
                for _ in 0..4 {
                    assert_eq!(read_prefix(path, 512).unwrap(), *marker);
                    let mut reader = EvidenceReader::open(path).unwrap();
                    reader.seek(SeekFrom::Start(3)).unwrap();
                    let mut tail = Vec::new();
                    reader.read_to_end(&mut tail).unwrap();
                    assert_eq!(tail, marker[3..]);
                }
            });
        }
    });
    for (path, marker) in files {
        assert_eq!(
            fs::read(ensure_local(&path, &AtomicBool::new(false)).unwrap()).unwrap(),
            marker
        );
    }
    // Reload the persisted descriptor; selection must preserve the original slot number.
    let saved: serde_json::Value = serde_json::from_reader(
        File::open(
            Path::new(&result.manifest_path)
                .parent()
                .unwrap()
                .join("source.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(saved["paths"].as_array().unwrap().len(), expected.len());
    let selected_case = tempfile::tempdir().unwrap();
    let (number, marker) = expected.last().unwrap();
    let selected =
        import_for_test(request(selected_case.path(), &image_path, Some(*number))).unwrap();
    assert_eq!(selected.paths.len(), 1);
    assert_eq!(
        read_prefix(&Path::new(&selected.paths[0]).join("SHARED.TXT"), 512).unwrap(),
        *marker
    );
    let missing_case = tempfile::tempdir().unwrap();
    assert!(import_for_test(request(missing_case.path(), &image_path, Some(99))).is_err());
    assert!(!import_root(missing_case.path(), "partition-test")
        .unwrap()
        .exists());
    assert_eq!(
        Sha256::digest(fs::read(&image_path).unwrap()),
        original_hash
    );
}

#[test]
fn multiple_primary_mbr_partitions_import_and_read_independently() {
    let (bytes, expected) = mbr();
    check_volumes(bytes, &expected);
}

#[test]
fn extended_mbr_logical_partitions_import_without_container() {
    let (bytes, expected) = extended();
    check_volumes(bytes, &expected);
}

#[test]
fn nonsequential_gpt_partitions_import_and_read_independently() {
    let (bytes, expected) = gpt();
    check_volumes(bytes, &expected);
}

#[test]
fn mixed_supported_and_unformatted_partitions() {
    let (mut bytes, _) = mbr();
    bytes[8192 * SECTOR..(8192 + VOLUME_SECTORS as usize) * SECTOR].fill(0);
    let temp = tempfile::tempdir().unwrap();
    let image = temp.path().join("mixed.img");
    fs::write(&image, bytes).unwrap();
    let case = tempfile::tempdir().unwrap();
    let result = import_for_test(request(case.path(), &image, None)).unwrap();
    assert_eq!(result.paths.len(), 1);
    assert_eq!(result.warnings.len(), 1);
    assert!(result.warnings[0].contains("Skipped partition 2"));
    assert_eq!(
        read_prefix(&Path::new(&result.paths[0]).join("SHARED.TXT"), 512).unwrap(),
        b"primary one"
    );
    let saved: serde_json::Value = serde_json::from_reader(
        File::open(
            Path::new(&result.manifest_path)
                .parent()
                .unwrap()
                .join("source.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(saved["warnings"][0], result.warnings[0]);
    let selected_case = tempfile::tempdir().unwrap();
    let error = import_for_test(request(selected_case.path(), &image, Some(2)))
        .err()
        .unwrap();
    assert!(error.contains("Partition 2"));
    assert!(!import_root(selected_case.path(), "partition-test")
        .unwrap()
        .exists());
}

#[test]
fn all_unformatted_partitions_fail_without_partial_import() {
    let (mut bytes, _) = mbr();
    for start in [2048, 8192] {
        bytes[start * SECTOR..(start + VOLUME_SECTORS as usize) * SECTOR].fill(0);
    }
    let temp = tempfile::tempdir().unwrap();
    let image = temp.path().join("empty.img");
    fs::write(&image, bytes).unwrap();
    let case = tempfile::tempdir().unwrap();
    let error = import_for_test(request(case.path(), &image, None))
        .err()
        .unwrap();
    assert!(error.contains("No supported filesystem partitions"));
    assert!(!import_root(case.path(), "partition-test").unwrap().exists());
}

#[test]
fn corrupt_recognized_filesystem_is_not_silently_skipped() {
    let (mut bytes, _) = mbr();
    // FAT signature remains present, but its cluster geometry is invalid.
    bytes[8192 * SECTOR + 13] = 0;
    let temp = tempfile::tempdir().unwrap();
    let image = temp.path().join("corrupt.img");
    fs::write(&image, bytes).unwrap();
    let case = tempfile::tempdir().unwrap();
    let error = import_for_test(request(case.path(), &image, None))
        .err()
        .unwrap();
    assert!(error.contains("Partition 2"));
    assert!(error.contains("corrupt FAT"));
    assert!(!import_root(case.path(), "partition-test").unwrap().exists());
}
