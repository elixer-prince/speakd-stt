use pipewire as pw;
use pw::spa::param::audio::{AudioFormat, AudioInfoRaw};
use pw::spa::pod::serialize::PodSerializer;
use pw::spa::pod::{Object, Pod, Value};
use pw::spa::utils::Direction;
use pw::stream::{StreamFlags, StreamRc, StreamState};
use std::cell::RefCell;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};

const SAMPLE_RATE: u32 = 16_000;
const MAX_RECORDING_SAMPLES: usize = SAMPLE_RATE as usize * 120;

#[derive(Debug)]
pub enum CaptureEvent {
    Ready,
    RecordingStarted,
    AudioReady(Vec<f32>),
    RecordingLimitReached(Vec<f32>),
    Failed(String),
}

#[derive(Clone, Copy)]
enum CaptureCommand {
    Start,
    Stop,
    Shutdown,
}

#[derive(Default)]
struct CaptureBuffer {
    recording: bool,
    samples: Vec<f32>,
}

pub struct PipewireCapture {
    command_sender: pw::channel::Sender<CaptureCommand>,
    events: Receiver<CaptureEvent>,
    worker: Option<JoinHandle<()>>,
}

impl PipewireCapture {
    pub fn new() -> Result<Self, String> {
        let (command_sender, command_receiver) = pw::channel::channel();
        let (event_sender, events) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("pipewire-capture".to_owned())
            .spawn(move || {
                if let Err(error) = run_pipewire_loop(command_receiver, event_sender.clone()) {
                    let _ = event_sender.send(CaptureEvent::Failed(error));
                }
            })
            .map_err(|error| format!("Could not start the PipeWire capture thread: {error}"))?;

        Ok(Self {
            command_sender,
            events,
            worker: Some(worker),
        })
    }

    pub fn start(&self) -> Result<(), String> {
        self.command_sender
            .send(CaptureCommand::Start)
            .map_err(|_| "PipeWire capture is unavailable".to_owned())
    }

    pub fn stop(&self) -> Result<(), String> {
        self.command_sender
            .send(CaptureCommand::Stop)
            .map_err(|_| "PipeWire capture is unavailable".to_owned())
    }

    pub fn try_recv(&self) -> Result<CaptureEvent, TryRecvError> {
        self.events.try_recv()
    }
}

impl Drop for PipewireCapture {
    fn drop(&mut self) {
        let _ = self.command_sender.send(CaptureCommand::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run_pipewire_loop(
    command_receiver: pw::channel::Receiver<CaptureCommand>,
    event_sender: Sender<CaptureEvent>,
) -> Result<(), String> {
    pw::init();

    let mainloop = pw::main_loop::MainLoopRc::new(None)
        .map_err(|error| format!("Could not create the PipeWire main loop: {error:?}"))?;
    let context = pw::context::ContextRc::new(&mainloop, None)
        .map_err(|error| format!("Could not create a PipeWire context: {error:?}"))?;
    let core = context
        .connect_rc(None)
        .map_err(|error| format!("Could not connect to PipeWire: {error:?}"))?;

    let mut properties = pw::properties::PropertiesBox::new();
    properties.insert(*pw::keys::MEDIA_TYPE, "Audio");
    properties.insert(*pw::keys::MEDIA_CATEGORY, "Capture");
    properties.insert(*pw::keys::MEDIA_ROLE, "Communication");
    properties.insert(*pw::keys::NODE_DESCRIPTION, "Local Dictation Microphone");

    let stream = StreamRc::new(core, "local-dictation-capture", properties)
        .map_err(|error| format!("Could not create a PipeWire capture stream: {error:?}"))?;
    let capture_buffer = Rc::new(RefCell::new(CaptureBuffer::default()));
    let listener = stream
        .add_local_listener_with_user_data(capture_buffer.clone())
        .state_changed({
            let event_sender = event_sender.clone();
            move |_, buffer, _, new_state| {
                if let StreamState::Error(error) = new_state {
                    buffer.borrow_mut().recording = false;
                    let _ = event_sender.send(CaptureEvent::Failed(format!(
                        "PipeWire microphone error: {error}"
                    )));
                }
            }
        })
        .process({
            let process_events = event_sender.clone();
            move |stream, buffer| {
                let mut capture = buffer.borrow_mut();
                if !capture.recording {
                    return;
                }

                let Some(mut audio_buffer) = stream.dequeue_buffer() else {
                    return;
                };
                let Some(data) = audio_buffer.datas_mut().first_mut() else {
                    return;
                };
                let chunk = data.chunk();
                let start = chunk.offset() as usize;
                let size = chunk.size() as usize;
                let Some(bytes) = data.data() else {
                    return;
                };
                let end = start.saturating_add(size).min(bytes.len());
                let Some(bytes) = bytes.get(start..end) else {
                    return;
                };

                append_audio_samples(&mut capture.samples, bytes);

                if capture.samples.len() >= MAX_RECORDING_SAMPLES {
                    capture.recording = false;
                    let samples = std::mem::take(&mut capture.samples);
                    let _ = stream.set_active(false);
                    let _ = process_events.send(CaptureEvent::RecordingLimitReached(samples));
                }
            }
        })
        .register()
        .map_err(|error| format!("Could not register the PipeWire stream listener: {error:?}"))?;

    let mut audio_info = AudioInfoRaw::new();
    audio_info.set_format(AudioFormat::F32LE);
    audio_info.set_rate(SAMPLE_RATE);
    audio_info.set_channels(1);
    let mut position = [0; 64];
    position[0] = pw::spa::sys::SPA_AUDIO_CHANNEL_MONO;
    audio_info.set_position(position);
    let format = Value::Object(Object {
        type_: pw::spa::sys::SPA_TYPE_OBJECT_Format,
        id: pw::spa::sys::SPA_PARAM_EnumFormat,
        properties: audio_info.into(),
    });
    let serialized = PodSerializer::serialize(Cursor::new(Vec::new()), &format)
        .map_err(|error| format!("Could not prepare the PipeWire audio format: {error:?}"))?;
    let bytes = serialized.0.into_inner();
    let format_pod = Pod::from_bytes(&bytes)
        .ok_or_else(|| "Could not encode the PipeWire audio format".to_owned())?;
    let mut params = [format_pod];
    stream
        .connect(
            Direction::Input,
            None,
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS | StreamFlags::INACTIVE,
            &mut params,
        )
        .map_err(|error| format!("Could not connect the PipeWire microphone stream: {error:?}"))?;

    let command_stream = stream.clone();
    let command_buffer = capture_buffer.clone();
    let command_events = event_sender.clone();
    let command_mainloop = mainloop.clone();
    let _commands = command_receiver.attach(mainloop.loop_(), move |command| match command {
        CaptureCommand::Start => {
            let mut capture = command_buffer.borrow_mut();
            if capture.recording {
                return;
            }
            capture.samples.clear();
            capture.recording = true;
            drop(capture);

            if let Err(error) = command_stream.set_active(true) {
                command_buffer.borrow_mut().recording = false;
                let _ = command_events.send(CaptureEvent::Failed(format!(
                    "Could not start microphone capture: {error:?}"
                )));
            } else {
                let _ = command_events.send(CaptureEvent::RecordingStarted);
            }
        }
        CaptureCommand::Stop => {
            let samples = {
                let mut capture = command_buffer.borrow_mut();
                if !capture.recording {
                    return;
                }
                capture.recording = false;
                std::mem::take(&mut capture.samples)
            };

            if let Err(error) = command_stream.set_active(false) {
                let _ = command_events.send(CaptureEvent::Failed(format!(
                    "Could not stop microphone capture: {error:?}"
                )));
            } else {
                let _ = command_events.send(CaptureEvent::AudioReady(samples));
            }
        }
        CaptureCommand::Shutdown => {
            let _ = command_stream.set_active(false);
            command_mainloop.quit();
        }
    });

    event_sender
        .send(CaptureEvent::Ready)
        .map_err(|_| "The dictation window closed before PipeWire became ready".to_owned())?;
    mainloop.run();
    drop(listener);
    Ok(())
}

fn append_audio_samples(samples: &mut Vec<f32>, bytes: &[u8]) {
    let remaining = MAX_RECORDING_SAMPLES.saturating_sub(samples.len());
    samples.extend(
        bytes
            .chunks_exact(std::mem::size_of::<f32>())
            .take(remaining)
            .map(|sample| f32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]])),
    );
}

#[cfg(test)]
mod tests {
    use super::{append_audio_samples, MAX_RECORDING_SAMPLES, SAMPLE_RATE};

    #[test]
    fn capture_limits_recordings_to_two_minutes() {
        assert_eq!(MAX_RECORDING_SAMPLES, SAMPLE_RATE as usize * 120);
    }

    #[test]
    fn captured_f32_samples_use_the_whisper_rate() {
        assert_eq!(SAMPLE_RATE, 16_000);
    }

    #[test]
    fn little_endian_pipewire_audio_is_decoded_to_float_samples() {
        let expected = [-1.0_f32, 0.25, 1.0];
        let bytes = expected
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect::<Vec<_>>();
        let mut captured = Vec::new();

        append_audio_samples(&mut captured, &bytes);

        assert_eq!(captured, expected);
    }

    #[test]
    fn captured_audio_is_bounded_to_two_minutes() {
        let mut captured = vec![0.0; MAX_RECORDING_SAMPLES - 1];
        append_audio_samples(&mut captured, &[0; 8]);

        assert_eq!(captured.len(), MAX_RECORDING_SAMPLES);
    }
}
