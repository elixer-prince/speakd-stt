use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
const WHISPER_TINY_FILENAME: &str = "ggml-tiny.bin";
const WHISPER_TINY_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-tiny.bin";
const WHISPER_TINY_SIZE: u64 = 77_691_713;
const WHISPER_TINY_SHA256: &str =
    "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21";
const COHERE_FULL_FILENAME: &str = "cohere-transcribe-2.0-Q8_0.gguf";
const COHERE_FULL_URL: &str = "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/c5ee570b152bafdede71a08da15a10526d889209/cohere-transcribe-2.0-Q8_0.gguf";
const COHERE_FULL_SIZE: u64 = 2_352_361_856;
const COHERE_FULL_SHA256: &str = "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca";
const COHERE_NANO_FILENAME: &str = "cohere-transcribe-2.0-nano-Q8_0.gguf";
const COHERE_NANO_URL: &str = "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/cohere-transcribe-2.0-nano-Q8_0.gguf";
const COHERE_NANO_SIZE: u64 = 527_797_280;
const COHERE_NANO_SHA256: &str = "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DownloadableModel {
    WhisperTiny,
    CohereTranscribe2,
    CohereTranscribe2Nano,
}

impl DownloadableModel {
    pub fn from_ui_index(index: u32) -> Self {
        match index {
            0 => Self::WhisperTiny,
            1 => Self::CohereTranscribe2,
            _ => Self::CohereTranscribe2Nano,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::WhisperTiny => "Whisper tiny",
            Self::CohereTranscribe2 => "Cohere Transcribe 2",
            Self::CohereTranscribe2Nano => "Cohere Transcribe 2 Nano",
        }
    }

    fn details(self) -> (&'static str, &'static str, u64, &'static str) {
        match self {
            Self::WhisperTiny => (
                WHISPER_TINY_FILENAME,
                WHISPER_TINY_URL,
                WHISPER_TINY_SIZE,
                WHISPER_TINY_SHA256,
            ),
            Self::CohereTranscribe2 => (
                COHERE_FULL_FILENAME,
                COHERE_FULL_URL,
                COHERE_FULL_SIZE,
                COHERE_FULL_SHA256,
            ),
            Self::CohereTranscribe2Nano => (
                COHERE_NANO_FILENAME,
                COHERE_NANO_URL,
                COHERE_NANO_SIZE,
                COHERE_NANO_SHA256,
            ),
        }
    }
}

pub fn model_path(model: DownloadableModel) -> io::Result<PathBuf> {
    Ok(crate::app_data::app_data_directory()?
        .join("models")
        .join(model.details().0))
}

pub fn download_model<F>(model: DownloadableModel, mut progress: F) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64),
{
    let (filename, url, expected_size, expected_sha256) = model.details();
    let destination = model_path(model).map_err(|error| error.to_string())?;
    match fs::metadata(&destination) {
        Ok(_) => {
            verify_file(&destination, expected_size, expected_sha256).map_err(|error| {
                format!("The existing {filename} model failed its integrity check: {error}")
            })?;
            return Ok(destination);
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("Could not inspect the model file: {error}")),
    }

    let parent = destination
        .parent()
        .ok_or_else(|| "could not determine the model directory".to_owned())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("Could not create the model directory: {error}"))?;

    let response = ureq::get(url)
        .call()
        .map_err(|error| format!("Could not download the model: {error}"))?;
    let reader = response.into_body().into_reader();
    install_model_from_reader(
        reader,
        &destination,
        expected_size,
        expected_sha256,
        |received, total| {
            progress(received, total);
        },
    )
    .map_err(|error| format!("Could not install the model: {error}"))?;

    Ok(destination)
}

fn verify_file(path: &Path, expected_size: u64, expected_sha256: &str) -> io::Result<()> {
    let file = File::open(path)?;
    verify_reader(file, expected_size, expected_sha256, |_, _| {})
}

fn install_model_from_reader<R, F>(
    mut reader: R,
    destination: &Path,
    expected_size: u64,
    expected_sha256: &str,
    mut progress: F,
) -> io::Result<()>
where
    R: Read,
    F: FnMut(u64, u64),
{
    let partial_extension = destination
        .extension()
        .and_then(|extension| extension.to_str())
        .map_or_else(
            || "partial".to_owned(),
            |extension| format!("{extension}.partial"),
        );
    let partial_path = destination.with_extension(partial_extension);
    let install_result = (|| {
        let mut file = File::create(&partial_path)?;
        let mut hasher = Sha256::new();
        let mut received = 0_u64;
        let mut buffer = [0_u8; 64 * 1024];

        loop {
            let count = reader.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            received = received.saturating_add(count as u64);
            if received > expected_size {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "download exceeded the expected model size",
                ));
            }
            file.write_all(&buffer[..count])?;
            hasher.update(&buffer[..count]);
            progress(received, expected_size);
        }

        if received != expected_size {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("expected {expected_size} bytes, received {received}"),
            ));
        }
        file.sync_all()?;

        let actual_sha256 = digest_hex(hasher.finalize());
        if actual_sha256 != expected_sha256 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "SHA-256 checksum does not match the published model",
            ));
        }

        fs::rename(&partial_path, destination)?;
        Ok(())
    })();

    if install_result.is_err() {
        let _ = fs::remove_file(partial_path);
    }
    install_result
}

fn verify_reader<R, F>(
    mut reader: R,
    expected_size: u64,
    expected_sha256: &str,
    mut progress: F,
) -> io::Result<()>
where
    R: Read,
    F: FnMut(u64, u64),
{
    let mut hasher = Sha256::new();
    let mut received = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];

    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        received = received.saturating_add(count as u64);
        if received > expected_size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "model file exceeds the expected size",
            ));
        }
        hasher.update(&buffer[..count]);
        progress(received, expected_size);
    }

    if received != expected_size {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!("expected {expected_size} bytes, received {received}"),
        ));
    }
    let actual_sha256 = digest_hex(hasher.finalize());
    if actual_sha256 != expected_sha256 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "SHA-256 checksum does not match the published model",
        ));
    }
    Ok(())
}

fn digest_hex(digest: impl AsRef<[u8]>) -> String {
    digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::install_model_from_reader;
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::io::Cursor;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_path() -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "dictation-model-{}-{unique}.bin",
            std::process::id()
        ))
    }

    fn checksum(data: &[u8]) -> String {
        super::digest_hex(Sha256::digest(data))
    }

    #[test]
    fn valid_download_is_verified_then_atomically_installed() {
        let path = temporary_path();
        let bytes = b"small model fixture";
        let mut last_progress = 0;

        install_model_from_reader(
            Cursor::new(bytes),
            &path,
            bytes.len() as u64,
            &checksum(bytes),
            |received, total| {
                assert_eq!(total, bytes.len() as u64);
                last_progress = received;
            },
        )
        .expect("verified model should be installed");

        assert_eq!(fs::read(&path).expect("model should exist"), bytes);
        assert_eq!(last_progress, bytes.len() as u64);
        fs::remove_file(path).expect("temporary model should be removed");
    }

    #[test]
    fn invalid_checksum_does_not_leave_a_partial_model() {
        let path = temporary_path();
        let result =
            install_model_from_reader(Cursor::new(b"wrong model"), &path, 11, "00", |_, _| {});

        assert!(result.is_err());
        assert!(!path.exists());
        assert!(!path.with_extension("bin.partial").exists());
    }

    #[test]
    fn truncated_download_is_rejected_and_cleaned_up() {
        let path = temporary_path();
        let result = install_model_from_reader(
            Cursor::new(b"short"),
            &path,
            20,
            &checksum(b"short"),
            |_, _| {},
        );

        assert!(result.is_err());
        assert!(!path.exists());
        assert!(!path.with_extension("bin.partial").exists());
    }
}
