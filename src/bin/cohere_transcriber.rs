use std::env;
use std::io::{self, Read, Write};
use std::path::Path;
use transcribe_cpp::{Model, RunOptions, TranscriptStyle};

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let model_path = env::args_os()
        .nth(1)
        .ok_or_else(|| "Usage: cohere-transcriber <model.gguf>".to_owned())?;
    let model_path = Path::new(&model_path);
    let samples = read_audio_samples(io::stdin().lock())?;
    if samples.is_empty() {
        return Err("No audio samples were provided".to_owned());
    }

    let model = Model::load(model_path)
        .map_err(|error| format!("Could not load the Cohere model: {error}"))?;
    let mut session = model
        .session()
        .map_err(|error| format!("Could not create a Cohere inference session: {error}"))?;
    let options = RunOptions {
        transcript_style: TranscriptStyle::Clean,
        ..RunOptions::default()
    };
    let transcript = session
        .run(&samples, &options)
        .map_err(|error| format!("Local Cohere transcription failed: {error}"))?;
    io::stdout()
        .lock()
        .write_all(transcript.text.as_bytes())
        .map_err(|error| format!("Could not write the Cohere transcript: {error}"))
}

fn read_audio_samples(mut reader: impl Read) -> Result<Vec<f32>, String> {
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read captured audio: {error}"))?;
    if bytes.len() % std::mem::size_of::<f32>() != 0 {
        return Err("Audio input did not contain complete 32-bit samples".to_owned());
    }

    let samples: Vec<f32> = bytes
        .chunks_exact(std::mem::size_of::<f32>())
        .map(|sample| f32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]]))
        .collect();
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err("Audio input contained a non-finite sample".to_owned());
    }
    Ok(samples)
}

#[cfg(test)]
mod tests {
    use super::read_audio_samples;
    use std::io::Cursor;

    #[test]
    fn reads_little_endian_float_samples() {
        let samples = [0.25_f32, -0.5_f32];
        let bytes: Vec<u8> = samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();

        assert_eq!(read_audio_samples(Cursor::new(bytes)).unwrap(), samples);
    }

    #[test]
    fn rejects_incomplete_or_non_finite_samples() {
        assert!(read_audio_samples(Cursor::new([1, 2, 3])).is_err());
        assert!(read_audio_samples(Cursor::new(f32::NAN.to_le_bytes())).is_err());
    }
}
