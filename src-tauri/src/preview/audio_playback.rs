//! Stream CAF decoding into a disposable WAV; never modify source evidence.
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant, UNIX_EPOCH},
};
use symphonia::core::{
    codecs::audio::AudioDecoderOptions,
    formats::{probe::Hint, TrackType},
    io::{MediaSource, MediaSourceStream},
};

const MAX_WAV_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_DECODE_TIME: Duration = Duration::from_secs(120);
type Requests = Mutex<HashMap<String, Arc<AtomicBool>>>;
static REQUESTS: OnceLock<Requests> = OnceLock::new();
static WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

#[tauri::command]
pub async fn prepare_audio_preview(
    app: tauri::AppHandle,
    path: String,
    request_id: String,
) -> Result<String, String> {
    use tauri::Manager;
    let cache = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("audio-previews");
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let mut requests = REQUESTS
            .get_or_init(Default::default)
            .lock()
            .map_err(|e| e.to_string())?;
        if requests.contains_key(&request_id) {
            return Err("Audio preview request already exists.".into());
        }
        requests.insert(request_id.clone(), cancelled.clone());
    }
    let result = async {
        let permit = WORKERS.acquire().await.map_err(|e| e.to_string())?;
        let work = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            cached_caf_preview(Path::new(&path), &cache, &cancelled)
        })
        .await
        .map_err(|e| format!("Audio preview decoding failed: {e}"))??;
        Ok(work.to_string_lossy().into_owned())
    }
    .await;
    if let Ok(mut requests) = REQUESTS.get_or_init(Default::default).lock() {
        requests.remove(&request_id);
    }
    result
}

#[tauri::command]
pub fn cancel_audio_preview(request_id: String) {
    if let Ok(requests) = REQUESTS.get_or_init(Default::default).lock() {
        if let Some(cancelled) = requests.get(&request_id) {
            cancelled.store(true, Ordering::Relaxed);
        }
    }
}

fn checkpoint(cancelled: &AtomicBool, started: Instant) -> io::Result<()> {
    if cancelled.load(Ordering::Relaxed) {
        // Interrupted is retried by read_exact, which would prevent cancellation.
        return Err(io::Error::other("Audio preview cancelled."));
    }
    if started.elapsed() > MAX_DECODE_TIME {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "Audio preview decoding timed out.",
        ));
    }
    Ok(())
}

struct Source {
    file: File,
    cancelled: Arc<AtomicBool>,
    started: Instant,
    data_size_patch: Option<(u64, [u8; 8])>,
    read_budget: Arc<AtomicU64>,
}
impl Read for Source {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        checkpoint(&self.cancelled, self.started)?;
        if bytes.is_empty() {
            return Ok(0);
        }
        let allowed = bytes
            .len()
            .min(self.read_budget.load(Ordering::Relaxed) as usize);
        if allowed == 0 {
            return Err(io::Error::other(
                "CAF audio packet or metadata exceeds the preview read budget.",
            ));
        }
        let position = if self.data_size_patch.is_some() {
            self.file.stream_position()?
        } else {
            0
        };
        let count = self.file.read(&mut bytes[..allowed])?;
        self.read_budget.fetch_sub(count as u64, Ordering::Relaxed);
        if let Some((offset, patch)) = self.data_size_patch {
            for (index, value) in patch.iter().enumerate() {
                let absolute = offset + index as u64;
                if absolute >= position && absolute < position + count as u64 {
                    bytes[(absolute - position) as usize] = *value;
                }
            }
        }
        Ok(count)
    }
}
impl Seek for Source {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        checkpoint(&self.cancelled, self.started)?;
        self.file.seek(position)
    }
}
impl MediaSource for Source {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        self.file.metadata().ok().map(|info| info.len())
    }
}

fn fingerprint(path: &Path) -> Result<String, String> {
    let info = fs::metadata(path).map_err(|e| e.to_string())?;
    let modified = info
        .modified()
        .map_err(|e| e.to_string())?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let canonical = fs::canonicalize(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    hash.update(b"caf-pcm16-v1\0");
    hash.update(canonical.to_string_lossy().as_bytes());
    hash.update(info.len().to_le_bytes());
    hash.update(modified.to_le_bytes());
    Ok(format!("{:x}", hash.finalize()))
}

fn validate_caf(source: &mut Source) -> Result<(), String> {
    let size = source.byte_len().ok_or("Cannot determine CAF file size.")?;
    let mut header = [0; 52];
    source.read_exact(&mut header).map_err(|e| e.to_string())?;
    let desc =
        super::caf::description(&header).ok_or("Invalid or unsupported CAF audio description.")?;
    if !desc.rate.is_finite()
        || desc.rate <= 0.0
        || desc.rate > 768_000.0
        || desc.channels == 0
        || desc.channels > 32
        || desc.bytes_per_packet > 8 * 1024 * 1024
        || desc.frames_per_packet > 1_048_576
    {
        return Err("CAF audio parameters exceed the preview limits.".into());
    }
    let mut position = 8u64;
    let mut found_data = false;
    for _ in 0..4096 {
        if position == size {
            source.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
            return if found_data {
                Ok(())
            } else {
                Err("CAF file has no audio data chunk.".into())
            };
        }
        source
            .seek(SeekFrom::Start(position))
            .map_err(|e| e.to_string())?;
        let mut chunk = [0; 12];
        source
            .read_exact(&mut chunk)
            .map_err(|e| format!("Incomplete CAF chunk header: {e}"))?;
        let length = i64::from_be_bytes(chunk[4..12].try_into().unwrap());
        if &chunk[..4] == b"data" {
            found_data = true;
            if length == -1 && size.saturating_sub(position + 12) >= 4 {
                let actual_size = size - position - 12;
                if desc.bytes_per_packet > 0
                    && (actual_size - 4) % u64::from(desc.bytes_per_packet) != 0
                {
                    return Err("CAF file ends with an incomplete audio packet.".into());
                }
                // CAF allows a final data chunk of unknown length. Present its
                // available size to the demuxer without modifying the evidence.
                source.data_size_patch = Some((position + 4, actual_size.to_be_bytes()));
                source.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
                return Ok(());
            }
            if length < 4 {
                return Err("Invalid CAF audio data chunk.".into());
            }
            if desc.bytes_per_packet > 0
                && (length as u64 - 4) % u64::from(desc.bytes_per_packet) != 0
            {
                return Err("CAF audio contains an incomplete packet.".into());
            }
        } else if !(0..=16 * 1024 * 1024).contains(&length) {
            return Err("CAF metadata chunk exceeds the preview limit.".into());
        }
        if length < 0 {
            return Err("Invalid CAF chunk size.".into());
        }
        let end = position
            .checked_add(12)
            .and_then(|start| start.checked_add(length as u64))
            .filter(|end| *end <= size)
            .ok_or("CAF file is truncated; a chunk extends beyond the available bytes.")?;
        if &chunk[..4] == b"pakt" {
            if length < 24 {
                return Err("Invalid CAF packet table.".into());
            }
            let mut count = [0; 8];
            source.read_exact(&mut count).map_err(|e| e.to_string())?;
            if !(0..=1_000_000).contains(&i64::from_be_bytes(count)) {
                return Err("CAF packet table exceeds the preview limit.".into());
            }
        }
        if &chunk[..4] == b"chan" {
            if length < 12 {
                return Err("Invalid CAF channel layout.".into());
            }
            let mut layout = [0; 12];
            source.read_exact(&mut layout).map_err(|e| e.to_string())?;
            let count = u32::from_be_bytes(layout[8..12].try_into().unwrap());
            if count > 32 || length < 12 + i64::from(count) * 20 {
                return Err("CAF channel layout exceeds the preview limits.".into());
            }
        }
        position = end;
    }
    Err("CAF file contains too many chunks to preview.".into())
}

fn wav_header(channels: u16, rate: u32, data_bytes: u32) -> [u8; 44] {
    let mut header = [0; 44];
    header[..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&(data_bytes + 36).to_le_bytes());
    header[8..16].copy_from_slice(b"WAVEfmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes());
    header[20..22].copy_from_slice(&1u16.to_le_bytes());
    header[22..24].copy_from_slice(&channels.to_le_bytes());
    header[24..28].copy_from_slice(&rate.to_le_bytes());
    header[28..32].copy_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    header[32..34].copy_from_slice(&(channels * 2).to_le_bytes());
    header[34..36].copy_from_slice(&16u16.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    header
}

fn valid_cached_wav(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut header = [0; 44];
    file.read_exact(&mut header).is_ok()
        && &header[..4] == b"RIFF"
        && &header[8..16] == b"WAVEfmt "
        && &header[36..40] == b"data"
        && file.metadata().is_ok_and(|info| {
            info.len() == 44 + u64::from(u32::from_le_bytes(header[40..44].try_into().unwrap()))
        })
}

pub(super) fn cached_caf_preview(
    path: &Path,
    cache: &Path,
    cancelled: &Arc<AtomicBool>,
) -> Result<PathBuf, String> {
    let started = Instant::now();
    checkpoint(cancelled, started).map_err(|e| e.to_string())?;
    let key = fingerprint(path)?;
    let output = cache.join(format!("{key}.wav"));
    if valid_cached_wav(&output) {
        return Ok(output);
    }
    let read_budget = Arc::new(AtomicU64::new(32 * 1024 * 1024));
    let mut source = Source {
        file: File::open(path).map_err(|e| e.to_string())?,
        cancelled: cancelled.clone(),
        started,
        data_size_patch: None,
        read_budget: read_budget.clone(),
    };
    validate_caf(&mut source)?;
    let mut hint = Hint::new();
    hint.with_extension("caf");
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(&hint, stream, Default::default(), Default::default())
        .map_err(|e| format!("Cannot read CAF audio: {e}"))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("CAF file has no audio track.")?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or("CAF audio format is unavailable.")?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| format!("This CAF audio encoding is unsupported: {e}"))?;
    let track_id = track.id;
    fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    let mut temporary = tempfile::NamedTempFile::new_in(cache).map_err(|e| e.to_string())?;
    let mut data_bytes = 0u64;
    let mut layout = None;
    {
        let mut writer = BufWriter::new(temporary.as_file_mut());
        writer.write_all(&[0; 44]).map_err(|e| e.to_string())?;
        let mut samples = Vec::<i16>::new();
        let mut encoded = Vec::<u8>::new();
        loop {
            // A malicious variable-sized packet must not cause the demuxer to
            // grow an allocation to the size of the entire evidence file.
            read_budget.store(16 * 1024 * 1024, Ordering::Relaxed);
            let Some(packet) = format
                .next_packet()
                .map_err(|e| format!("Cannot read CAF audio packet: {e}"))?
            else {
                break;
            };
            checkpoint(cancelled, started).map_err(|e| e.to_string())?;
            if packet.track_id != track_id {
                continue;
            }
            let decoded = decoder
                .decode(&packet)
                .map_err(|e| format!("Cannot decode CAF audio packet: {e}"))?;
            let rate = decoded.spec().rate();
            let channels = decoded.spec().channels().count();
            if rate == 0 || rate > 768_000 || channels == 0 || channels > 32 {
                return Err("Decoded CAF audio parameters exceed the preview limits.".into());
            }
            if layout.is_some_and(|old| old != (rate, channels as u16)) {
                return Err("CAF audio changes format during playback.".into());
            }
            layout = Some((rate, channels as u16));
            let count = decoded.samples_interleaved();
            if count > 8 * 1024 * 1024
                || data_bytes.saturating_add(count as u64 * 2) > MAX_WAV_BYTES
            {
                return Err("Decoded audio exceeds the 1 GiB preview limit.".into());
            }
            samples.resize(count, 0);
            decoded.copy_to_slice_interleaved(&mut samples);
            encoded.clear();
            encoded.reserve(count * 2);
            for sample in &samples {
                encoded.extend_from_slice(&sample.to_le_bytes());
            }
            writer.write_all(&encoded).map_err(|e| e.to_string())?;
            data_bytes += encoded.len() as u64;
        }
        let (rate, channels) = layout
            .filter(|_| data_bytes > 0)
            .ok_or("CAF file contains no decodable audio samples.")?;
        writer.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        writer
            .write_all(&wav_header(channels, rate, data_bytes as u32))
            .map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
    }
    checkpoint(cancelled, started).map_err(|e| e.to_string())?;
    if fingerprint(path)? != key {
        return Err(
            "Audio file changed while preparing its preview. Retry to load it again.".into(),
        );
    }
    temporary.persist(&output).map_err(|e| e.to_string())?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::super::caf::tests::fixture;
    use super::*;

    fn convert(bytes: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("recording.caf");
        fs::write(&source, bytes).unwrap();
        let output = cached_caf_preview(
            &source,
            &root.path().join("cache"),
            &Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        (root, source, output)
    }

    #[test]
    fn pcm_endianness_is_converted_without_changing_original_samples() {
        let samples = [0i16, 1000, -1000, i16::MIN, i16::MAX];
        for little in [false, true] {
            let payload: Vec<u8> = samples
                .iter()
                .flat_map(|s| {
                    if little {
                        s.to_le_bytes()
                    } else {
                        s.to_be_bytes()
                    }
                })
                .collect();
            let caf = fixture(b"lpcm", if little { 2 } else { 0 }, 16, 2, 1, &payload);
            let (_root, source, output) = convert(&caf);
            let wave = fs::read(&output).unwrap();
            assert_eq!(&wave[..4], b"RIFF");
            assert_eq!(&wave[8..16], b"WAVEfmt ");
            assert_eq!(
                &wave[44..],
                samples
                    .iter()
                    .flat_map(|s| s.to_le_bytes())
                    .collect::<Vec<_>>()
            );
            assert_eq!(fs::read(source).unwrap(), caf);
        }
    }

    #[test]
    fn floating_point_and_apple_ima4_caf_are_playable_pcm() {
        let float_payload: Vec<u8> = [0f32, 0.5, -0.5]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        let (_root, _, output) = convert(&fixture(b"lpcm", 3, 32, 4, 1, &float_payload));
        let wave = fs::read(output).unwrap();
        let samples: Vec<i16> = wave[44..]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(samples, [0, 16384, -16384]);
        let (_root, _, output) = convert(&fixture(b"ima4", 0, 0, 34, 64, &[0; 34]));
        let wave = fs::read(output).unwrap();
        assert_eq!(wave.len(), 44 + 64 * 2);
        assert!(wave[44..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn cache_reuse_and_source_changes_are_fingerprinted() {
        let caf = fixture(b"lpcm", 2, 16, 2, 1, &[0; 8]);
        let (root, source, output) = convert(&caf);
        let before = fs::metadata(&output).unwrap().modified().unwrap();
        let again = cached_caf_preview(
            &source,
            &root.path().join("cache"),
            &Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        assert_eq!(again, output);
        assert_eq!(fs::metadata(&again).unwrap().modified().unwrap(), before);
        fs::write(&source, fixture(b"lpcm", 2, 16, 2, 1, &[0; 12])).unwrap();
        assert_ne!(
            cached_caf_preview(
                &source,
                &root.path().join("cache"),
                &Arc::new(AtomicBool::new(false))
            )
            .unwrap(),
            output
        );
    }

    #[test]
    fn unknown_length_recordings_decode_without_modifying_the_original_header() {
        let mut caf = fixture(b"lpcm", 2, 16, 2, 1, &[0; 16]);
        caf[56..64].copy_from_slice(&(-1i64).to_be_bytes());
        let (_root, source, output) = convert(&caf);
        assert_eq!(fs::read(output).unwrap().len(), 44 + 16);
        assert_eq!(fs::read(source).unwrap(), caf);
    }

    #[test]
    fn cancellation_during_io_is_not_retried_as_an_interrupted_read() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("source.caf");
        fs::write(&path, [0; 16]).unwrap();
        let token = Arc::new(AtomicBool::new(false));
        let mut source = Source {
            file: File::open(path).unwrap(),
            cancelled: token.clone(),
            started: Instant::now(),
            data_size_patch: None,
            read_budget: Arc::new(AtomicU64::new(32)),
        };
        token.store(true, Ordering::Relaxed);
        let error = source.read_exact(&mut [0; 8]).unwrap_err();
        assert_ne!(error.kind(), io::ErrorKind::Interrupted);
        assert!(error.to_string().contains("cancelled"));
    }

    #[test]
    fn malformed_packets_cannot_read_unbounded_data_before_decoding() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("oversized.caf");
        fs::write(&path, [0; 16]).unwrap();
        let mut source = Source {
            file: File::open(path).unwrap(),
            cancelled: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            data_size_patch: None,
            read_budget: Arc::new(AtomicU64::new(4)),
        };
        assert!(source
            .read_exact(&mut [0; 8])
            .unwrap_err()
            .to_string()
            .contains("read budget"));
    }

    #[test]
    fn malformed_unsupported_and_cancelled_previews_do_not_publish_partial_files() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bad.caf");
        let cache = root.path().join("cache");
        let mut truncated = fixture(b"lpcm", 2, 16, 2, 1, &[0; 8]);
        truncated.pop();
        fs::write(&path, truncated).unwrap();
        assert!(
            cached_caf_preview(&path, &cache, &Arc::new(AtomicBool::new(false)))
                .unwrap_err()
                .contains("truncated")
        );
        fs::write(&path, fixture(b"MAC3", 0, 0, 2, 6, &[0; 8])).unwrap();
        assert!(cached_caf_preview(&path, &cache, &Arc::new(AtomicBool::new(false))).is_err());
        assert!(
            cached_caf_preview(&path, &cache, &Arc::new(AtomicBool::new(true)))
                .unwrap_err()
                .contains("cancelled")
        );
        assert!(!cache.exists() || fs::read_dir(&cache).unwrap().count() == 0);
    }
}
