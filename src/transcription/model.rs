use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const APP_CONFIG_DIRECTORY: &str = "fedora-offline-dictation";
const MODEL_CONFIG_FILE: &str = "model-path";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelStatus {
    NotConfigured,
    Missing(PathBuf),
    NotAFile(PathBuf),
    Ready(PathBuf),
}

impl ModelStatus {
    pub fn from_path(path: Option<PathBuf>) -> Self {
        let Some(path) = path else {
            return Self::NotConfigured;
        };

        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => Self::Ready(path),
            Ok(_) => Self::NotAFile(path),
            Err(_) => Self::Missing(path),
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::NotConfigured => "Model: choose a local Whisper or Cohere model file".to_owned(),
            Self::Missing(path) => format!("Model not found or inaccessible: {}", path.display()),
            Self::NotAFile(path) => format!("Model path is not a file: {}", path.display()),
            Self::Ready(path) => format!("Model ready: {}", path.display()),
        }
    }
}

pub fn load_configured_path() -> Option<PathBuf> {
    let value = fs::read_to_string(config_file_path()?).ok()?;
    let path = value.trim();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

pub fn save_configured_path(path: &Path) -> io::Result<()> {
    let config_file = config_file_path()
        .ok_or_else(|| io::Error::other("could not determine the user config directory"))?;
    let directory = config_file
        .parent()
        .ok_or_else(|| io::Error::other("could not determine the app config directory"))?;
    fs::create_dir_all(directory)?;
    fs::write(config_file, path.to_string_lossy().as_bytes())
}

pub fn clear_configured_path() -> io::Result<()> {
    let Some(config_file) = config_file_path() else {
        return Ok(());
    };

    match fs::remove_file(config_file) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn config_file_path() -> Option<PathBuf> {
    let config_directory = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;

    Some(
        config_directory
            .join(APP_CONFIG_DIRECTORY)
            .join(MODEL_CONFIG_FILE),
    )
}

#[cfg(test)]
mod tests {
    use super::ModelStatus;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_path(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .as_nanos();
        std::env::temp_dir().join(format!("dictation-{name}-{}-{unique}", std::process::id()))
    }

    #[test]
    fn missing_path_is_reported() {
        let path = temporary_path("missing");
        assert_eq!(
            ModelStatus::from_path(Some(path.clone())),
            ModelStatus::Missing(path)
        );
    }

    #[test]
    fn directory_is_not_accepted_as_a_model_file() {
        let path = temporary_path("directory");
        fs::create_dir(&path).expect("temporary directory should be created");
        assert_eq!(
            ModelStatus::from_path(Some(path.clone())),
            ModelStatus::NotAFile(path.clone())
        );
        fs::remove_dir(path).expect("temporary directory should be removed");
    }

    #[test]
    fn regular_file_is_accepted_as_a_model_path() {
        let path = temporary_path("model");
        fs::write(&path, b"model fixture").expect("temporary model file should be created");
        assert_eq!(
            ModelStatus::from_path(Some(path.clone())),
            ModelStatus::Ready(path.clone())
        );
        fs::remove_file(path).expect("temporary model file should be removed");
    }

    #[test]
    fn absent_path_requests_model_selection() {
        assert_eq!(ModelStatus::from_path(None), ModelStatus::NotConfigured);
    }
}
