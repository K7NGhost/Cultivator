use std::io::{self, Read, Seek, SeekFrom};

/// Inspect box headers only; never read video payloads or change evidence.
pub fn incomplete_mp4_size(reader: &mut (impl Read + Seek)) -> io::Result<Option<(u64, u64)>> {
    let available = reader.seek(SeekFrom::End(0))?;
    if available < 8 {
        return Ok(None);
    }
    reader.seek(SeekFrom::Start(0))?;
    let mut header = [0; 8];
    reader.read_exact(&mut header)?;
    if &header[4..] != b"ftyp" {
        return Ok(None);
    }
    let mut position = 0u64;
    // Bound work for malformed files containing huge numbers of tiny boxes.
    for _ in 0..1024 {
        if position == available {
            return Ok(None);
        }
        // Snapchat may append application padding after the last complete box.
        // No header here declares additional media bytes, so do not invent one.
        if available - position < 8 {
            return Ok(None);
        }
        reader.seek(SeekFrom::Start(position))?;
        reader.read_exact(&mut header)?;
        let mut size = u64::from(u32::from_be_bytes(header[..4].try_into().unwrap()));
        let mut header_size = 8;
        if size == 0 {
            return Ok(None);
        } // Extends to the end of the file.
        if size == 1 {
            if available - position < 16 {
                return Ok(Some((available, position + 16)));
            }
            let mut extended = [0; 8];
            reader.read_exact(&mut extended)?;
            size = u64::from_be_bytes(extended);
            header_size = 16;
        }
        if size < header_size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid MP4 box size",
            ));
        }
        let end = position
            .checked_add(size)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "MP4 box size overflow"))?;
        if end > available {
            return Ok(Some((available, end)));
        }
        position = end;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn mp4(size: u32, payload: &[u8]) -> Vec<u8> {
        let mut data = b"\0\0\0\x0cftypisom".to_vec();
        data.extend(size.to_be_bytes());
        data.extend(b"mdat");
        data.extend(payload);
        data
    }

    #[test]
    fn identifies_truncated_media_without_reading_payload() {
        assert_eq!(
            incomplete_mp4_size(&mut Cursor::new(mp4(100, &[1; 20]))).unwrap(),
            Some((40, 112))
        );
    }

    #[test]
    fn complete_and_open_ended_media_are_not_marked_incomplete() {
        for size in [28, 0] {
            assert_eq!(
                incomplete_mp4_size(&mut Cursor::new(mp4(size, &[1; 20]))).unwrap(),
                None
            );
        }
        assert_eq!(
            incomplete_mp4_size(&mut Cursor::new(b"not an mp4 file")).unwrap(),
            None
        );
    }

    #[test]
    fn supports_extended_sizes_and_missing_headers() {
        let mut data = mp4(1, &100u64.to_be_bytes());
        assert_eq!(
            incomplete_mp4_size(&mut Cursor::new(&data)).unwrap(),
            Some((28, 112))
        );
        data.truncate(24);
        assert_eq!(
            incomplete_mp4_size(&mut Cursor::new(&data)).unwrap(),
            Some((24, 28))
        );
        data.truncate(15);
        assert_eq!(incomplete_mp4_size(&mut Cursor::new(&data)).unwrap(), None);
    }

    #[test]
    fn invalid_sizes_are_errors() {
        assert!(incomplete_mp4_size(&mut Cursor::new(mp4(4, &[]))).is_err());
    }
}
