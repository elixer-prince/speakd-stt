use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const RECORDINGS_DIRECTORY: &str = "recordings";
const RECORDING_PREFIX: &str = "recording-";
const SAMPLE_RATE: u32 = 16_000;

#[derive(Clone, Debug)]
pub struct Recording {
    pub path: PathBuf,
    pub duration: Duration,
    pub modified: SystemTime,
}

pub fn save_recording(samples: &[f32]) -> io::Result<PathBuf> {
    let history_directory = crate::app_data::app_data_directory()?.join(RECORDINGS_DIRECTORY);
    save_recording_in(&history_directory, samples)
}

pub fn list_recordings() -> io::Result<Vec<Recording>> {
    let history_directory = crate::app_data::app_data_directory()?.join(RECORDINGS_DIRECTORY);
    list_recordings_in(&history_directory)
}

pub fn delete_recording(path: &Path) -> io::Result<()> {
    let history_directory = crate::app_data::app_data_directory()?.join(RECORDINGS_DIRECTORY);
    delete_recording_in(&history_directory, path)
}

fn save_recording_in(history_directory: &Path, samples: &[f32]) -> io::Result<PathBuf> {
    if samples.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "recording contains no audio samples",
        ));
    }
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recording contains a non-finite audio sample",
        ));
    }

    fs::create_dir_all(history_directory)?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let filename = format!(
        "{RECORDING_PREFIX}{}-{}-{}.wav",
        timestamp.as_secs(),
        timestamp.subsec_nanos(),
        std::process::id()
    );
    let destination = history_directory.join(filename);
    let partial_path = destination.with_extension("wav.partial");

    let save_result = (|| {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&partial_path, spec).map_err(|error| {
            io::Error::other(format!("could not create WAV recording: {error}"))
        })?;
        for sample in samples {
            let pcm_sample = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
            writer.write_sample(pcm_sample).map_err(|error| {
                io::Error::other(format!("could not write WAV recording: {error}"))
            })?;
        }
        writer.finalize().map_err(|error| {
            io::Error::other(format!("could not finalize WAV recording: {error}"))
        })?;
        File::open(&partial_path)?.sync_all()?;
        fs::rename(&partial_path, &destination)?;
        Ok(destination.clone())
    })();

    if save_result.is_err() {
        let _ = fs::remove_file(partial_path);
    }
    save_result
}

fn list_recordings_in(history_directory: &Path) -> io::Result<Vec<Recording>> {
    let entries = match fs::read_dir(history_directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut recordings = Vec::new();

    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        let is_recording = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(RECORDING_PREFIX))
            && path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"));
        if !is_recording {
            continue;
        }

        let metadata = entry.metadata()?;
        let modified = metadata.modified().unwrap_or(UNIX_EPOCH);
        let reader = hound::WavReader::open(&path).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("could not read recording {}: {error}", path.display()),
            )
        })?;
        let sample_rate = reader.spec().sample_rate;
        if sample_rate == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("recording {} has an invalid sample rate", path.display()),
            ));
        }
        let duration = Duration::from_secs_f64(reader.duration() as f64 / sample_rate as f64);
        recordings.push(Recording {
            path,
            duration,
            modified,
        });
    }

    recordings.sort_by(|first, second| second.modified.cmp(&first.modified));
    Ok(recordings)
}

fn delete_recording_in(history_directory: &Path, path: &Path) -> io::Result<()> {
    let canonical_directory = history_directory.canonicalize()?;
    let canonical_path = path.canonicalize()?;
    let is_recording = canonical_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(RECORDING_PREFIX))
        && canonical_path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"));

    if canonical_path.parent() != Some(canonical_directory.as_path()) || !is_recording {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "only recordings in the app's history directory can be deleted",
        ));
    }
    fs::remove_file(canonical_path)
}

#[cfg(test)]
mod tests {
    use super::{delete_recording_in, list_recordings_in, save_recording_in, SAMPLE_RATE};
    use std::fs;
    use std::io;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_directory() -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("dictation-history-{}-{unique}", std::process::id()));
        fs::create_dir_all(&path).expect("temporary history directory should be created");
        path
    }

    #[test]
    fn recordings_are_saved_listed_playable_wavs_and_removable() {
        let directory = temporary_directory();
        let samples = [0.0_f32, 0.5, -0.5, 1.0];
        let path = save_recording_in(&directory, &samples).expect("recording should be saved");

        let recordings = list_recordings_in(&directory).expect("recordings should be listed");
        assert_eq!(recordings.len(), 1);
        assert_eq!(recordings[0].path, path);
        assert_eq!(
            recordings[0].duration.as_secs_f64(),
            samples.len() as f64 / SAMPLE_RATE as f64
        );

        let mut reader = hound::WavReader::open(&path).expect("saved recording should be a WAV");
        assert_eq!(reader.spec().channels, 1);
        assert_eq!(reader.spec().sample_rate, SAMPLE_RATE);
        assert_eq!(reader.spec().bits_per_sample, 16);
        let decoded: Vec<i16> = reader
            .samples()
            .collect::<Result<_, _>>()
            .expect("saved samples should be readable");
        assert_eq!(decoded, vec![0, 16_384, -16_384, i16::MAX]);

        delete_recording_in(&directory, &path).expect("recording should be removable");
        assert!(list_recordings_in(&directory)
            .expect("history should list after removal")
            .is_empty());
        fs::remove_dir_all(directory).expect("temporary history should be removed");
    }

    #[test]
    fn deleting_files_outside_history_is_rejected() {
        let directory = temporary_directory();
        let outside = directory.with_extension("wav");
        fs::write(&outside, b"not a managed recording").expect("outside file should be created");

        let error = delete_recording_in(&directory, &outside).expect_err("outside path must fail");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);

        fs::remove_file(outside).expect("outside test file should be removed");
        fs::remove_dir_all(directory).expect("temporary history should be removed");
    }

    #[test]
    fn empty_and_non_finite_recordings_are_rejected() {
        let directory = temporary_directory();

        assert!(save_recording_in(&directory, &[]).is_err());
        assert!(save_recording_in(&directory, &[f32::NAN]).is_err());
        assert!(list_recordings_in(&directory)
            .expect("invalid samples should not leave history files")
            .is_empty());

        fs::remove_dir_all(directory).expect("temporary history should be removed");
    }

    #[test]
    fn malformed_history_audio_is_rejected() {
        let directory = temporary_directory();
        let path = directory.join("recording-1-2-3.wav");
        fs::write(&path, b"not a WAV recording").expect("invalid WAV fixture should be written");

        let error = list_recordings_in(&directory).expect_err("malformed WAV should be rejected");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);

        fs::remove_dir_all(directory).expect("temporary history should be removed");
    }
}
