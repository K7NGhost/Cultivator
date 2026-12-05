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
fn raw_auxiliary_images_do_not_rollback_readable_images_in_either_order() {
    let temp = tempfile::tempdir().unwrap();
    let main = temp.path().join("main.bin");
    let boot = temp.path().join("boot.bin");
    let rpmb = temp.path().join("rpmb.bin");
    let (disk, expected) = mbr();
    fs::write(&main, &disk).unwrap();
    fs::write(&boot, vec![0x42; 4096]).unwrap();
    fs::write(&rpmb, vec![0; 4096]).unwrap();
    for paths in [[&main, &boot, &rpmb], [&boot, &rpmb, &main]] {
        let case = tempfile::tempdir().unwrap();
        let mut input = request(case.path(), &main, None);
        input.paths = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let originals = input.paths.clone();
        let result = import_for_test(input).unwrap();
        assert_eq!(result.paths.len(), 2);
        assert_eq!(result.files, 2);
        assert_eq!(result.original_paths, originals);
        assert_eq!(
            result
                .warnings
                .iter()
                .filter(|w| w.contains("no supported filesystem"))
                .count(),
            2
        );
        for (path, (_, marker)) in result.paths.iter().zip(&expected) {
            assert_eq!(
                read_prefix(&Path::new(path).join("SHARED.TXT"), 512).unwrap(),
                *marker
            );
        }
    }
    assert_eq!(
        Sha256::digest(fs::read(main).unwrap()),
        Sha256::digest(disk)
    );
    assert_eq!(fs::read(boot).unwrap(), vec![0x42; 4096]);
    assert_eq!(fs::read(rpmb).unwrap(), vec![0; 4096]);
}

#[test]
fn bundle_with_only_raw_images_still_fails_without_partial_import() {
    let temp = tempfile::tempdir().unwrap();
    let boot = temp.path().join("boot.bin");
    let rpmb = temp.path().join("rpmb.bin");
    fs::write(&boot, vec![0x42; 4096]).unwrap();
    fs::write(&rpmb, vec![0; 4096]).unwrap();
    let case = tempfile::tempdir().unwrap();
    let mut input = request(case.path(), &boot, None);
    input.paths.push(rpmb.to_string_lossy().into_owned());
    let error = import_for_test(input).err().unwrap();
    assert!(error.contains("No supported filesystem images"));
    assert!(!import_root(case.path(), "partition-test").unwrap().exists());
}

#[test]
fn image_with_only_unformatted_gpt_partitions_does_not_abort_other_images() {
    let (mut empty, _) = gpt();
    for start in [2048, 8192] {
        empty[start * SECTOR..(start + VOLUME_SECTORS as usize) * SECTOR].fill(0);
    }
    let temp = tempfile::tempdir().unwrap();
    let unsupported = temp.path().join("unformatted-gpt.bin");
    let main = temp.path().join("main.bin");
    fs::write(&unsupported, empty).unwrap();
    fs::write(&main, mbr().0).unwrap();
    let case = tempfile::tempdir().unwrap();
    let mut input = request(case.path(), &main, None);
    input
        .paths
        .insert(0, unsupported.to_string_lossy().into_owned());
    let result = import_for_test(input).unwrap();
    assert_eq!(result.paths.len(), 2);
    assert_eq!(result.files, 2);
    assert!(result
        .warnings
        .iter()
        .any(|w| w.contains("no supported filesystem partitions")));
}

#[test]
fn corrupt_recognized_standalone_volume_in_bundle_is_not_skipped() {
    let temp = tempfile::tempdir().unwrap();
    let main = temp.path().join("main.bin");
    let corrupt = temp.path().join("corrupt-fat.bin");
    fs::write(&main, mbr().0).unwrap();
    let mut volume = fat12(b"data");
    volume[13] = 0;
    fs::write(&corrupt, volume).unwrap();
    let case = tempfile::tempdir().unwrap();
    let mut input = request(case.path(), &main, None);
    input.paths.push(corrupt.to_string_lossy().into_owned());
    let error = import_for_test(input).err().unwrap();
    assert!(error.contains("corrupt FAT"));
    assert!(!import_root(case.path(), "partition-test").unwrap().exists());
}

#[test]
#[ignore = "requires CULTIVATOR_SMG550T1_DIR physical image bundle"]
fn real_samsung_physical_bundle_matches_tsk_filesystems_and_content() {
    let source = PathBuf::from(std::env::var("CULTIVATOR_SMG550T1_DIR").unwrap());
    let case = tempfile::tempdir().unwrap();
    let main = source.join("blk0_mmcblk0.bin");
    let mut input = request(case.path(), &main, None);
    input.paths.extend(
        [
            "blk8_mmcblk0boot0.bin",
            "blk16_mmcblk0boot1.bin",
            "blk24_mmcblk0rpmb.bin",
        ]
        .iter()
        .map(|name| source.join(name).to_string_lossy().into_owned()),
    );
    let result = import_for_test(input).unwrap();
    assert_eq!(result.paths.len(), 6);
    assert_eq!(result.files, 15301);
    assert_eq!(result.original_paths.len(), 4);
    for number in [3, 4, 17, 19, 20, 21] {
        assert!(result
            .paths
            .iter()
            .any(|p| p.ends_with(&format!("partition-{number}"))));
    }
    let system = result
        .paths
        .iter()
        .find(|p| p.ends_with("partition-19"))
        .unwrap();
    let build = indexed_entries(Path::new(system), true)
        .unwrap()
        .unwrap()
        .into_iter()
        .find(|e| e.evidence_path == "/build.prop")
        .unwrap()
        .local_path
        .unwrap();
    let prefix = read_prefix(&build, 4096).unwrap();
    // Independent Autopsy-bundled TSK result on the same source, first 4096 bytes.
    assert_eq!(
        format!("{:x}", Sha256::digest(&prefix)),
        "493c6b925579532b18ed447362c96cb44cdb14cf87e0f32917baf29012dc6b07"
    );
    let local = ensure_local(&build, &AtomicBool::new(false)).unwrap();
    let bytes = fs::read(local).unwrap();
    assert_eq!(bytes.len(), 4503);
    assert_eq!(&bytes[..prefix.len()], prefix);
    eprintln!("Samsung bundle: imported {} files across {} filesystems; all four original sources retained; SYSTEM content matches TSK", result.files, result.paths.len());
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
fn raw_gpt_4k_sector_geometry_survives_import_and_lazy_reads() {
    let (original, expected) = gpt();
    let sectors = original.len() / SECTOR;
    let mut disk = vec![0; sectors * 4096];
    disk[..SECTOR].copy_from_slice(&original[..SECTOR]);
    for lba in [1, sectors - 1] {
        disk[lba * 4096..lba * 4096 + SECTOR]
            .copy_from_slice(&original[lba * SECTOR..(lba + 1) * SECTOR]);
    }
    for lba in [2, sectors - 33] {
        disk[lba * 4096..lba * 4096 + 16384]
            .copy_from_slice(&original[lba * SECTOR..lba * SECTOR + 16384]);
    }
    for start in [2048, 8192] {
        disk[start * 4096..start * 4096 + VOLUME_SECTORS as usize * SECTOR]
            .copy_from_slice(&original[start * SECTOR..(start + VOLUME_SECTORS as usize) * SECTOR]);
    }
    check_volumes(disk, &expected);
}

#[test]
fn recovered_gpt_import_warnings_persist_and_lazy_read_uses_same_table() {
    for damage in 0..4 {
        let (mut disk, expected) = gpt();
        let tail = disk.len() - SECTOR;
        match damage {
            0 => disk[tail..].fill(0),
            1 => disk[SECTOR + 16] ^= 1,
            2 => put32(&mut disk, 458, u32::MAX),
            _ => disk.truncate(disk.len() - 33 * SECTOR),
        }
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("recovered.bin");
        fs::write(&source, &disk).unwrap();
        let case = tempfile::tempdir().unwrap();
        let result = import_for_test(request(case.path(), &source, None)).unwrap();
        assert_eq!(result.paths.len(), 2);
        assert!(!result.warnings.is_empty());
        for (path, (_, marker)) in result.paths.iter().zip(&expected) {
            let file = Path::new(path).join("SHARED.TXT");
            assert!(!file.exists());
            assert_eq!(read_prefix(&file, 512).unwrap(), *marker);
            assert_eq!(
                fs::read(ensure_local(&file, &AtomicBool::new(false)).unwrap()).unwrap(),
                *marker
            );
        }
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
        assert_eq!(saved["warnings"], serde_json::json!(result.warnings));
        assert_eq!(
            Sha256::digest(fs::read(&source).unwrap()),
            Sha256::digest(disk)
        );
    }
}

// A small, valid QNX6 volume: two inodes, one directory entry, two superblocks.
fn qnx6_volume() -> Vec<u8> {
    let mut volume = vec![0; 65536];
    let mut sb = vec![0; 512];
    put32(&mut sb, 0, 0x68191122);
    put64(&mut sb, 8, 1);
    put32(&mut sb, 48, 512);
    put32(&mut sb, 52, 2);
    put32(&mut sb, 60, 32);
    put64(&mut sb, 72, 256);
    let mut crc = 0u32;
    for byte in &sb[8..] {
        crc ^= u32::from(*byte) << 24;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & 0x80000000 != 0 { 0x04c11db7 } else { 0 };
        }
    }
    put32(&mut sb, 4, crc);
    volume[8192..8704].copy_from_slice(&sb);
    volume[28672..29184].copy_from_slice(&sb);
    for (inode, size, mode, block) in [(12288, 32, 0x41ed, 1), (12416, 8, 0x81a4, 2)] {
        put64(&mut volume, inode, size);
        put16(&mut volume, inode + 32, mode);
        put32(&mut volume, inode + 36, block);
        volume[inode + 101] = 1;
    }
    put32(&mut volume, 12800, 2);
    volume[12804] = 12;
    volume[12805..12817].copy_from_slice(b"EVIDENCE.TXT");
    volume[13312..13320].copy_from_slice(b"QNX DATA");
    volume
}

#[test]
fn qnx6_inside_gpt_imports_browses_and_extracts() {
    let (mut disk, _) = gpt();
    let volume = qnx6_volume();
    disk[2048 * SECTOR..2048 * SECTOR + VOLUME_SECTORS as usize * SECTOR].fill(0);
    disk[2048 * SECTOR..2048 * SECTOR + volume.len()].copy_from_slice(&volume);
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("qnx6-gpt.img");
    fs::write(&source, &disk).unwrap();
    let case = tempfile::tempdir().unwrap();
    let result = import_for_test(request(case.path(), &source, None)).unwrap();
    assert_eq!(result.paths.len(), 2);
    let files = crate::list_directory_entries_impl(result.paths[0].clone()).unwrap();
    assert_eq!(files[0].name, "EVIDENCE.TXT");
    let path = Path::new(&result.paths[0]).join("EVIDENCE.TXT");
    assert_eq!(read_prefix(&path, 512).unwrap(), b"QNX DATA");
    assert_eq!(
        fs::read(ensure_local(&path, &AtomicBool::new(false)).unwrap()).unwrap(),
        b"QNX DATA"
    );
    assert_eq!(
        Sha256::digest(fs::read(&source).unwrap()),
        Sha256::digest(disk)
    );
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
