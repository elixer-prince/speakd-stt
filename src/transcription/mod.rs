pub mod cohere;
pub mod model;
pub mod model_download;
pub mod whisper;

use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModelBackend {
    Whisper,
    Cohere,
}

pub fn backend_for_model_path(path: &Path) -> ModelBackend {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some(extension) if extension.eq_ignore_ascii_case("gguf") => ModelBackend::Cohere,
        _ => ModelBackend::Whisper,
    }
}

pub fn transcribe_with_selected_model(path: &Path, samples: &[f32]) -> Result<String, String> {
    match backend_for_model_path(path) {
        ModelBackend::Whisper => {
            whisper::run_with_transcriber(&mut whisper::WhisperTranscriber, path, samples)
        }
        ModelBackend::Cohere => {
            whisper::run_with_transcriber(&mut cohere::CohereTranscriber, path, samples)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{backend_for_model_path, ModelBackend};
    use std::path::Path;

    #[test]
    fn gguf_models_use_the_cohere_transcription_helper() {
        assert_eq!(
            backend_for_model_path(Path::new("cohere-model.gguf")),
            ModelBackend::Cohere
        );
        assert_eq!(
            backend_for_model_path(Path::new("COHERE-MODEL.GGUF")),
            ModelBackend::Cohere
        );
    }

    #[test]
    fn non_gguf_models_keep_using_whisper() {
        assert_eq!(
            backend_for_model_path(Path::new("ggml-tiny.bin")),
            ModelBackend::Whisper
        );
        assert_eq!(
            backend_for_model_path(Path::new("model")),
            ModelBackend::Whisper
        );
    }
}
