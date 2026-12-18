use super::whisper::Transcriber;
use std::env;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Default)]
pub struct CohereTranscriber;

impl Transcriber for CohereTranscriber {
    fn transcribe(&mut self, model_path: &Path, samples: &[f32]) -> Result<String, String> {
        let helper_path = cohere_helper_path()?;
        run_helper(&helper_path, model_path, samples)
    }
}

fn cohere_helper_path() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("COHERE_TRANSCRIBER_PATH") {
        return Ok(PathBuf::from(path));
    }

    let executable = env::current_exe()
        .map_err(|error| format!("Could not locate the dictation app: {error}"))?;
    let directory = executable
        .parent()
        .ok_or_else(|| "Could not locate the dictation app's binary directory".to_owned())?;
    let helper = directory.join("cohere-transcriber");
    if !helper.is_file() {
        return Err(format!(
            "The Cohere inference helper is missing at {}. Build and install the app's cohere-transcriber companion binary.",
            helper.display()
        ));
    }
    Ok(helper)
}

fn run_helper(helper_path: &Path, model_path: &Path, samples: &[f32]) -> Result<String, String> {
    if samples.is_empty() {
        return Err("No audio was captured. Hold the record button while speaking.".to_owned());
    }

    let mut child = Command::new(helper_path)
        .arg(model_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            format!(
                "Could not start the Cohere inference helper {}: {error}",
                helper_path.display()
            )
        })?;

    let mut input = child
        .stdin
        .take()
        .ok_or_else(|| "Could not send captured audio to the Cohere helper".to_owned())?;
    for chunk in samples.chunks(16_384) {
        let mut bytes = Vec::with_capacity(chunk.len() * std::mem::size_of::<f32>());
        for sample in chunk {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        input.write_all(&bytes).map_err(|error| {
            format!("Could not send captured audio to the Cohere helper: {error}")
        })?;
    }
    drop(input);

    let output = child
        .wait_with_output()
        .map_err(|error| format!("Could not read the Cohere helper result: {error}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if error.is_empty() {
            format!("Cohere transcription failed with {}", output.status)
        } else {
            format!("Cohere transcription failed: {error}")
        });
    }

    String::from_utf8(output.stdout)
        .map(|text| text.trim().to_owned())
        .map_err(|error| format!("Cohere helper returned invalid UTF-8: {error}"))
}

#[cfg(test)]
mod tests {
    use super::run_helper;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[cfg(unix)]
    fn temporary_helper(contents: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "dictation-cohere-helper-{}-{unique}",
            std::process::id()
        ));
        fs::write(&path, contents).expect("test helper should be written");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
            .expect("test helper should be executable");
        path
    }

    #[cfg(unix)]
    #[test]
    fn helper_receives_little_endian_float_audio_and_returns_text() {
        let helper = temporary_helper(
            "#!/bin/sh\nbytes=$(wc -c)\nprintf 'fixture transcript %s' \"$bytes\"\n",
        );
        let result = run_helper(
            &helper,
            PathBuf::from("model.gguf").as_path(),
            &[0.25, -0.5],
        );

        assert_eq!(result.as_deref(), Ok("fixture transcript 8"));
        fs::remove_file(helper).expect("test helper should be removed");
    }

    #[cfg(unix)]
    #[test]
    fn helper_failures_are_reported_to_the_caller() {
        let helper = temporary_helper("#!/bin/sh\nprintf 'fixture failure' >&2\nexit 9\n");
        let result = run_helper(&helper, PathBuf::from("model.gguf").as_path(), &[0.25]);

        assert_eq!(
            result,
            Err("Cohere transcription failed: fixture failure".to_owned())
        );
        fs::remove_file(helper).expect("test helper should be removed");
    }
}
