use std::path::Path;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub trait Transcriber: Send + 'static {
    fn transcribe(&mut self, model_path: &Path, samples: &[f32]) -> Result<String, String>;
}

#[derive(Default)]
pub struct WhisperTranscriber;

impl Transcriber for WhisperTranscriber {
    fn transcribe(&mut self, model_path: &Path, samples: &[f32]) -> Result<String, String> {
        transcribe_locally(model_path, samples)
    }
}

pub fn transcribe_locally(model_path: &Path, samples: &[f32]) -> Result<String, String> {
    if samples.is_empty() {
        return Err("No audio was captured. Hold the record button while speaking.".to_owned());
    }

    let context = WhisperContext::new_with_params(model_path, WhisperContextParameters::default())
        .map_err(|error| format!("Could not load the Whisper model: {error}"))?;
    let mut state = context
        .create_state()
        .map_err(|error| format!("Could not initialize Whisper inference: {error}"))?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_n_threads(
        std::thread::available_parallelism().map_or(1, |threads| threads.get().min(8) as i32),
    );
    params.set_language(Some("auto"));
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);

    state
        .full(params, samples)
        .map_err(|error| format!("Local transcription failed: {error}"))?;

    let mut transcript = String::new();
    for index in 0..state.full_n_segments() {
        let segment = state
            .get_segment(index)
            .ok_or_else(|| format!("Could not read Whisper result segment {index}"))?;
        transcript.push_str(
            &segment
                .to_str_lossy()
                .map_err(|error| format!("Could not decode Whisper result text: {error}"))?,
        );
    }

    Ok(transcript.trim().to_owned())
}

pub fn run_with_transcriber<T: Transcriber>(
    transcriber: &mut T,
    model_path: &Path,
    samples: &[f32],
) -> Result<String, String> {
    transcriber.transcribe(model_path, samples)
}

#[cfg(test)]
mod tests {
    use super::{run_with_transcriber, Transcriber};
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct FixtureTranscriber;

    impl Transcriber for FixtureTranscriber {
        fn transcribe(&mut self, model_path: &Path, samples: &[f32]) -> Result<String, String> {
            if model_path == Path::new("fixture-model.bin") && samples.len() == 16_000 {
                Ok("fixture transcript".to_owned())
            } else {
                Err("unexpected fixture input".to_owned())
            }
        }
    }

    fn load_audio_fixture() -> Vec<f32> {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "dictation-audio-fixture-{}-{timestamp}.wav",
            std::process::id()
        ));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer =
            hound::WavWriter::create(&path, spec).expect("temporary WAV fixture should be created");
        for sample_index in 0..16_000 {
            let phase = (sample_index as f32 * 440.0 * std::f32::consts::TAU) / 16_000.0;
            writer
                .write_sample(phase.sin() * 0.1)
                .expect("fixture sample should be written");
        }
        writer
            .finalize()
            .expect("temporary WAV fixture should be finalized");

        let reader = hound::WavReader::open(&path).expect("temporary WAV fixture should be read");
        let samples = reader
            .into_samples::<f32>()
            .map(|sample| sample.expect("fixture sample should decode"))
            .collect();
        std::fs::remove_file(path).expect("temporary WAV fixture should be removed");
        samples
    }

    #[test]
    fn stub_transcriber_supports_a_one_second_16khz_audio_fixture() {
        let audio_fixture = load_audio_fixture();
        let result = run_with_transcriber(
            &mut FixtureTranscriber,
            Path::new("fixture-model.bin"),
            &audio_fixture,
        );

        assert_eq!(result.as_deref(), Ok("fixture transcript"));
    }

    #[test]
    fn stub_transcriber_reports_unexpected_fixture_input() {
        let result = run_with_transcriber(
            &mut FixtureTranscriber,
            Path::new("fixture-model.bin"),
            &[0.0_f32; 12],
        );

        assert_eq!(result, Err("unexpected fixture input".to_owned()));
    }

    #[test]
    fn empty_audio_returns_an_actionable_error_before_loading_a_model() {
        let result = super::transcribe_locally(Path::new("missing-model.bin"), &[]);

        assert_eq!(
            result,
            Err("No audio was captured. Hold the record button while speaking.".to_owned())
        );
    }
}
