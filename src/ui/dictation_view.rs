use crate::audio::pipewire_capture::{CaptureEvent, PipewireCapture};
use crate::audio::recording_history::{delete_recording, list_recordings};
use crate::desktop_portal::{
    paste_feedback, shortcut_configuration_feedback, PortalEvent, PortalService,
};
use crate::transcription::model::{
    clear_configured_path, load_configured_path, save_configured_path, ModelStatus,
};
use crate::transcription::model_download::{download_model, DownloadableModel};
use crate::transcription::transcribe_with_selected_model;
use adw::prelude::*;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

enum ModelDownloadEvent {
    Progress(u64, u64),
    Finished(DownloadableModel, Result<PathBuf, String>),
}

struct TranscriptionOutcome {
    transcript: Result<String, String>,
    recording: Result<PathBuf, String>,
}

pub fn build(application: &adw::Application) -> gtk::Box {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&gtk::Label::new(Some("Local Dictation"))));
    let quit_button = gtk::Button::with_label("Quit");
    let application_for_quit = application.clone();
    quit_button.connect_clicked(move |_| {
        application_for_quit.quit();
    });
    header.pack_end(&quit_button);
    root.append(&header);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 14);
    content.set_margin_top(20);
    content.set_margin_bottom(20);
    content.set_margin_start(24);
    content.set_margin_end(24);
    root.append(&content);

    let intro = gtk::Label::new(Some(
        "Choose a local model for dictation. Cohere Transcribe 2 prioritizes accuracy; Nano and Whisper tiny use less memory.",
    ));
    intro.set_halign(gtk::Align::Start);
    intro.set_wrap(true);
    content.append(&intro);

    let model_heading = gtk::Label::new(Some("Transcription model"));
    model_heading.add_css_class("heading");
    model_heading.set_halign(gtk::Align::Start);
    content.append(&model_heading);

    let model_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let model_path = gtk::Entry::builder()
        .hexpand(true)
        .placeholder_text("Path to a local Whisper .bin or Cohere .gguf model")
        .build();
    if let Some(path) = load_configured_path() {
        model_path.set_text(&path.to_string_lossy());
    }
    model_row.append(&model_path);

    let browse_button = gtk::Button::with_label("Browse…");
    model_row.append(&browse_button);
    let apply_button = gtk::Button::with_label("Use model");
    model_row.append(&apply_button);
    content.append(&model_row);

    let model_status = gtk::Label::new(None);
    model_status.set_halign(gtk::Align::Start);
    model_status.set_wrap(true);
    content.append(&model_status);

    let model_download_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let model_download_choice = gtk::DropDown::from_strings(&[
        "Whisper tiny · ~78 MB",
        "Cohere Transcribe 2 Q8 · ~2.35 GB · best accuracy",
        "Cohere Transcribe 2 Nano Q8 · ~528 MB",
    ]);
    model_download_choice.set_selected(1);
    model_download_row.append(&model_download_choice);
    let download_button = gtk::Button::with_label("Download model");
    model_download_row.append(&download_button);
    content.append(&model_download_row);

    let model_resource_hint = gtk::Label::new(Some(
        "The full Cohere Q8 model is the accuracy-first choice (~2.35 GB of weights) and uses additional RAM during inference. Actual memory use varies by device and audio length; Nano is the lighter option (~528 MB). Downloads are user-approved and inference stays offline.",
    ));
    model_resource_hint.set_halign(gtk::Align::Start);
    model_resource_hint.set_wrap(true);
    content.append(&model_resource_hint);

    let model_download_progress = gtk::ProgressBar::new();
    model_download_progress.set_show_text(true);
    model_download_progress.set_text(Some("No model download in progress"));
    content.append(&model_download_progress);
    let model_ready = Rc::new(Cell::new(refresh_model_status(
        &model_path,
        &model_status,
        false,
    )));

    let microphone_status = gtk::Label::new(Some("Microphone: starting PipeWire capture…"));
    microphone_status.set_halign(gtk::Align::Start);
    microphone_status.set_wrap(true);
    content.append(&microphone_status);

    let global_status = gtk::Label::new(Some("Global shortcut: registering with the desktop…"));
    global_status.set_halign(gtk::Align::Start);
    global_status.set_hexpand(true);
    global_status.set_wrap(true);
    let shortcut_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    shortcut_row.append(&global_status);
    let configure_shortcut_button = gtk::Button::with_label("Change shortcut…");
    configure_shortcut_button.set_tooltip_text(Some(
        "Open the desktop's approved global shortcut configuration",
    ));
    shortcut_row.append(&configure_shortcut_button);
    content.append(&shortcut_row);

    let recording_button = gtk::Button::with_label("Hold to record");
    recording_button.set_sensitive(false);
    recording_button.set_tooltip_text(Some(
        "Download or select a local model and wait for microphone readiness",
    ));
    recording_button.add_css_class("suggested-action");
    content.append(&recording_button);

    let transcription_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let transcription_spinner = gtk::Spinner::new();
    transcription_row.append(&transcription_spinner);
    let transcription_status = gtk::Label::new(Some("Transcription is idle"));
    transcription_status.set_halign(gtk::Align::Start);
    transcription_status.set_hexpand(true);
    transcription_row.append(&transcription_status);
    content.append(&transcription_row);

    let transcript_heading = gtk::Label::new(Some("Transcript"));
    transcript_heading.add_css_class("heading");
    transcript_heading.set_halign(gtk::Align::Start);
    content.append(&transcript_heading);

    let transcript = gtk::TextView::builder()
        .editable(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .vexpand(true)
        .build();
    transcript.set_top_margin(10);
    transcript.set_bottom_margin(10);
    transcript.set_left_margin(10);
    transcript.set_right_margin(10);
    let transcript_frame = gtk::Frame::new(None);
    transcript_frame.set_vexpand(true);
    transcript_frame.set_child(Some(&transcript));
    content.append(&transcript_frame);

    let copy_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let copy_button = gtk::Button::with_label("Copy transcript");
    copy_button.set_sensitive(false);
    copy_row.append(&copy_button);
    let copy_status = gtk::Label::new(Some(
        "Nothing to copy yet. Record speech or type a transcript.",
    ));
    copy_status.set_halign(gtk::Align::Start);
    copy_status.set_hexpand(true);
    copy_status.set_wrap(true);
    copy_row.append(&copy_status);
    content.append(&copy_row);

    let history_expander = gtk::Expander::new(Some("Recording history"));
    let history_content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let history_status = gtk::Label::new(None);
    history_status.set_halign(gtk::Align::Start);
    history_status.set_wrap(true);
    history_content.append(&history_status);
    let history_list = gtk::ListBox::new();
    history_list.set_selection_mode(gtk::SelectionMode::None);
    let history_scrolled = gtk::ScrolledWindow::new();
    history_scrolled.set_min_content_height(140);
    history_scrolled.set_child(Some(&history_list));
    history_content.append(&history_scrolled);
    history_expander.set_child(Some(&history_content));
    history_expander.set_expanded(false);
    content.append(&history_expander);
    refresh_recording_history(&history_list, &history_status);

    let transcript_buffer = transcript.buffer();
    let button_for_buffer = copy_button.clone();
    let status_for_buffer = copy_status.clone();
    transcript_buffer.connect_changed(move |buffer| {
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
        if text.trim().is_empty() {
            button_for_buffer.set_sensitive(false);
            status_for_buffer.set_text("Nothing to copy yet. Record speech or type a transcript.");
        } else {
            button_for_buffer.set_sensitive(true);
            status_for_buffer.set_text("Transcript ready to copy");
        }
    });

    let buffer_for_copy = transcript_buffer.clone();
    let status_for_copy = copy_status.clone();
    copy_button.connect_clicked(move |_| {
        let text = buffer_for_copy.text(
            &buffer_for_copy.start_iter(),
            &buffer_for_copy.end_iter(),
            true,
        );
        match crate::clipboard::copy_text(&text) {
            Ok(()) => status_for_copy.set_text("Copied to clipboard · paste it into your app"),
            Err(error) => status_for_copy.set_text(&format!("Could not copy transcript: {error}")),
        }
    });

    let capture = match PipewireCapture::new() {
        Ok(capture) => Some(Rc::new(capture)),
        Err(error) => {
            microphone_status.set_text(&format!("Microphone unavailable: {error}"));
            None
        }
    };
    let capture_ready = Rc::new(Cell::new(false));
    let is_recording = Rc::new(Cell::new(false));
    let is_busy = Rc::new(Cell::new(false));
    let auto_paste_pending = Rc::new(Cell::new(false));
    let portal_service = Rc::new(PortalService::start());

    let portal_for_configuration = portal_service.clone();
    let status_for_configuration = global_status.clone();
    configure_shortcut_button.connect_clicked(move |button| {
        status_for_configuration.set_text("Opening desktop shortcut settings…");
        match portal_for_configuration.configure_shortcut() {
            Ok(()) => button.set_sensitive(false),
            Err(error) => {
                status_for_configuration.set_text(&shortcut_configuration_feedback(&Err(error)))
            }
        }
    });

    let path_for_apply = model_path.clone();
    let status_for_apply = model_status.clone();
    let ready_for_apply = model_ready.clone();
    let button_for_apply = recording_button.clone();
    let capture_ready_for_apply = capture_ready.clone();
    let busy_for_apply = is_busy.clone();
    apply_button.connect_clicked(move |_| {
        ready_for_apply.set(refresh_model_status(
            &path_for_apply,
            &status_for_apply,
            true,
        ));
        update_record_button(
            &button_for_apply,
            &ready_for_apply,
            &capture_ready_for_apply,
            &busy_for_apply,
        );
    });

    let path_for_enter = model_path.clone();
    let status_for_enter = model_status.clone();
    let ready_for_enter = model_ready.clone();
    let button_for_enter = recording_button.clone();
    let capture_ready_for_enter = capture_ready.clone();
    let busy_for_enter = is_busy.clone();
    model_path.connect_activate(move |_| {
        ready_for_enter.set(refresh_model_status(
            &path_for_enter,
            &status_for_enter,
            true,
        ));
        update_record_button(
            &button_for_enter,
            &ready_for_enter,
            &capture_ready_for_enter,
            &busy_for_enter,
        );
    });

    let path_for_browse = model_path.clone();
    let status_for_browse = model_status.clone();
    let ready_for_browse = model_ready.clone();
    let button_for_browse = recording_button.clone();
    let capture_ready_for_browse = capture_ready.clone();
    let busy_for_browse = is_busy.clone();
    browse_button.connect_clicked(move |button| {
        let Some(window) = button.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let chooser = gtk::FileChooserNative::new(
            Some("Choose a local transcription model"),
            Some(&window),
            gtk::FileChooserAction::Open,
            Some("Choose"),
            Some("Cancel"),
        );
        let path_entry = path_for_browse.clone();
        let status_label = status_for_browse.clone();
        let model_ready = ready_for_browse.clone();
        let record_button = button_for_browse.clone();
        let microphone_ready = capture_ready_for_browse.clone();
        let busy = busy_for_browse.clone();
        chooser.connect_response(move |dialog, response| {
            if response == gtk::ResponseType::Accept {
                if let Some(path) = dialog.file().and_then(|file| file.path()) {
                    path_entry.set_text(&path.to_string_lossy());
                    model_ready.set(refresh_model_status(&path_entry, &status_label, true));
                    update_record_button(&record_button, &model_ready, &microphone_ready, &busy);
                }
            }
            dialog.hide();
        });
        chooser.show();
    });

    let (model_download_sender, model_download_receiver) = mpsc::channel();
    let download_progress_for_click = model_download_progress.clone();
    let model_status_for_download = model_status.clone();
    let model_choice_for_download = model_download_choice.clone();
    download_button.connect_clicked(move |button| {
        let model = DownloadableModel::from_ui_index(model_choice_for_download.selected());
        button.set_sensitive(false);
        download_progress_for_click.set_fraction(0.0);
        download_progress_for_click
            .set_text(Some(&format!("Starting {} download…", model.name())));
        model_status_for_download.set_text(&format!(
            "Downloading {} from its pinned Hugging Face model release. Speech audio is never uploaded.",
            model.name()
        ));

        let sender = model_download_sender.clone();
        if let Err(error) = thread::Builder::new()
            .name("dictation-model-download".to_owned())
            .spawn(move || {
                let result = download_model(model, |received, total| {
                    let _ = sender.send(ModelDownloadEvent::Progress(received, total));
                });
                let _ = sender.send(ModelDownloadEvent::Finished(model, result));
            })
        {
            button.set_sensitive(true);
            model_status_for_download
                .set_text(&format!("Could not start the model download: {error}"));
            download_progress_for_click.set_text(Some("Download failed"));
        }
    });

    if capture.is_some() {
        let gesture = gtk::GestureClick::new();
        gesture.set_button(1);
        gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
        recording_button.add_controller(gesture.clone());

        let capture_for_press = capture.clone();
        let path_for_press = model_path.clone();
        let model_status_for_press = model_status.clone();
        let ready_for_press = model_ready.clone();
        let microphone_ready_for_press = capture_ready.clone();
        let busy_for_press = is_busy.clone();
        let recording_for_press = is_recording.clone();
        let auto_paste_for_press = auto_paste_pending.clone();
        let button_for_press = recording_button.clone();
        let microphone_status_for_press = microphone_status.clone();
        gesture.connect_pressed(move |gesture, _, _, _| {
            if start_recording(
                capture_for_press.as_deref(),
                &path_for_press,
                &model_status_for_press,
                &ready_for_press,
                &microphone_ready_for_press,
                &busy_for_press,
                &recording_for_press,
                &auto_paste_for_press,
                &microphone_status_for_press,
                &button_for_press,
                false,
            ) {
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        });

        let capture_for_release = capture.clone();
        let recording_for_release = is_recording.clone();
        let auto_paste_for_release = auto_paste_pending.clone();
        let busy_for_release = is_busy.clone();
        let button_for_release = recording_button.clone();
        let transcription_status_for_release = transcription_status.clone();
        let microphone_status_for_release = microphone_status.clone();
        let model_ready_for_release = model_ready.clone();
        let capture_ready_for_release = capture_ready.clone();
        gesture.connect_released(move |_, _, _, _| {
            stop_recording(
                capture_for_release.as_deref(),
                &recording_for_release,
                &auto_paste_for_release,
                &busy_for_release,
                &button_for_release,
                &transcription_status_for_release,
                &microphone_status_for_release,
                &model_ready_for_release,
                &capture_ready_for_release,
            );
        });
    }

    let (transcription_sender, transcription_receiver) = mpsc::channel::<TranscriptionOutcome>();
    let capture_for_events = capture.clone();
    let model_ready_for_events = model_ready.clone();
    let capture_ready_for_events = capture_ready.clone();
    let busy_for_events = is_busy.clone();
    let recording_for_events = is_recording.clone();
    let button_for_events = recording_button.clone();
    let microphone_status_for_events = microphone_status.clone();
    let transcription_status_for_events = transcription_status.clone();
    let transcription_spinner_for_events = transcription_spinner.clone();
    let transcript_for_events = transcript.clone();
    let auto_paste_for_events = auto_paste_pending.clone();
    let portal_for_events = portal_service.clone();
    let global_status_for_events = global_status.clone();
    let configure_shortcut_button_for_events = configure_shortcut_button.clone();
    let copy_status_for_events = copy_status.clone();
    let history_list_for_events = history_list.clone();
    let history_status_for_events = history_status.clone();
    let download_button_for_events = download_button.clone();
    let download_progress_for_events = model_download_progress.clone();
    let model_status_for_events = model_status.clone();
    gtk::glib::timeout_add_local(Duration::from_millis(50), move || {
        while let Ok(event) = portal_for_events.try_recv() {
            match event {
                PortalEvent::ShortcutReady(trigger) => global_status_for_events.set_text(&format!(
                    "Global shortcut ready: {trigger} toggles recording. Global recordings auto-paste."
                )),
                PortalEvent::ShortcutUnavailable(error) => global_status_for_events
                    .set_text(&format!("Global shortcut unavailable: {error}")),
                PortalEvent::ShortcutConfigurationFinished(result) => {
                    configure_shortcut_button_for_events.set_sensitive(true);
                    global_status_for_events
                        .set_text(&shortcut_configuration_feedback(&result));
                }
                PortalEvent::ToggleRecording => {
                    if recording_for_events.get() {
                        stop_recording(
                            capture_for_events.as_deref(),
                            &recording_for_events,
                            &auto_paste_for_events,
                            &busy_for_events,
                            &button_for_events,
                            &transcription_status_for_events,
                            &microphone_status_for_events,
                            &model_ready_for_events,
                            &capture_ready_for_events,
                        );
                    } else {
                        start_recording(
                            capture_for_events.as_deref(),
                            &model_path,
                            &model_status_for_events,
                            &model_ready_for_events,
                            &capture_ready_for_events,
                            &busy_for_events,
                            &recording_for_events,
                            &auto_paste_for_events,
                            &microphone_status_for_events,
                            &button_for_events,
                            true,
                        );
                    }
                }
                PortalEvent::PasteFinished(result) => {
                    copy_status_for_events.set_text(&paste_feedback(&result));
                }
            }
        }

        while let Ok(event) = model_download_receiver.try_recv() {
            match event {
                ModelDownloadEvent::Progress(received, total) => {
                    if total > 0 {
                        download_progress_for_events.set_fraction(received as f64 / total as f64);
                        download_progress_for_events.set_text(Some(&format!(
                            "Downloading {:.1} / {:.1} MiB",
                            received as f64 / (1024.0 * 1024.0),
                            total as f64 / (1024.0 * 1024.0),
                        )));
                    }
                }
                ModelDownloadEvent::Finished(model, Ok(path)) => {
                    download_button_for_events.set_sensitive(true);
                    model_path.set_text(&path.to_string_lossy());
                    model_ready_for_events.set(refresh_model_status(
                        &model_path,
                        &model_status_for_events,
                        true,
                    ));
                    download_progress_for_events.set_fraction(1.0);
                    download_progress_for_events
                        .set_text(Some(&format!("{} downloaded and verified", model.name())));
                    update_record_button(
                        &button_for_events,
                        &model_ready_for_events,
                        &capture_ready_for_events,
                        &busy_for_events,
                    );
                }
                ModelDownloadEvent::Finished(model, Err(error)) => {
                    download_button_for_events.set_sensitive(true);
                    download_progress_for_events.set_text(Some("Download failed"));
                    model_status_for_events
                        .set_text(&format!("{} download failed: {error}", model.name()));
                }
            }
        }

        if let Some(capture) = capture_for_events.as_ref() {
            loop {
                let event = match capture.try_recv() {
                    Ok(event) => event,
                    Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected) => break,
                };
                match event {
                    CaptureEvent::Ready => {
                        capture_ready_for_events.set(true);
                        microphone_status_for_events
                            .set_text("Microphone ready · hold the button while speaking");
                        update_record_button(
                            &button_for_events,
                            &model_ready_for_events,
                            &capture_ready_for_events,
                            &busy_for_events,
                        );
                    }
                    CaptureEvent::RecordingStarted => {
                        recording_for_events.set(true);
                        microphone_status_for_events.set_text("Microphone: recording");
                    }
                    CaptureEvent::AudioReady(samples) => {
                        begin_transcription(
                            samples,
                            &model_path,
                            &transcription_sender,
                            &transcription_status_for_events,
                            &transcription_spinner_for_events,
                            &busy_for_events,
                            &button_for_events,
                            &model_ready_for_events,
                            &capture_ready_for_events,
                            &auto_paste_for_events,
                        );
                    }
                    CaptureEvent::RecordingLimitReached(samples) => {
                        recording_for_events.set(false);
                        button_for_events.set_label("Transcribing…");
                        microphone_status_for_events.set_text("Two-minute recording limit reached");
                        begin_transcription(
                            samples,
                            &model_path,
                            &transcription_sender,
                            &transcription_status_for_events,
                            &transcription_spinner_for_events,
                            &busy_for_events,
                            &button_for_events,
                            &model_ready_for_events,
                            &capture_ready_for_events,
                            &auto_paste_for_events,
                        );
                    }
                    CaptureEvent::Failed(error) => {
                        recording_for_events.set(false);
                        auto_paste_for_events.set(false);
                        capture_ready_for_events.set(false);
                        busy_for_events.set(false);
                        button_for_events.set_label("Hold to record");
                        microphone_status_for_events
                            .set_text(&format!("Microphone unavailable: {error}"));
                        transcription_spinner_for_events.stop();
                        update_record_button(
                            &button_for_events,
                            &model_ready_for_events,
                            &capture_ready_for_events,
                            &busy_for_events,
                        );
                    }
                }
            }
        }

        while let Ok(outcome) = transcription_receiver.try_recv() {
            transcription_spinner_for_events.stop();
            busy_for_events.set(false);
            button_for_events.set_label("Hold to record");
            match outcome.recording {
                Ok(_) => {
                    refresh_recording_history(&history_list_for_events, &history_status_for_events)
                }
                Err(error) => history_status_for_events
                    .set_text(&format!("Could not save recording to history: {error}")),
            }
            let result = outcome.transcript;
            match result {
                Ok(text) if text.is_empty() => {
                    auto_paste_for_events.set(false);
                    transcription_status_for_events
                        .set_text("No speech was recognized. Try recording again.");
                }
                Ok(text) => {
                    transcript_for_events.buffer().set_text(&text);
                    if auto_paste_for_events.replace(false) {
                        match crate::clipboard::copy_text(&text) {
                            Ok(()) => {
                                copy_status_for_events.set_text(
                                    "Transcript copied · requesting auto-paste permission…",
                                );
                                if let Err(error) = portal_for_events.paste_into_focused_app() {
                                    copy_status_for_events.set_text(&paste_feedback(&Err(error)));
                                }
                                transcription_status_for_events.set_text(
                                    "Transcription complete · sending paste to the focused app",
                                );
                            }
                            Err(error) => {
                                copy_status_for_events
                                    .set_text(&format!("Could not copy transcript: {error}"));
                            }
                        }
                    } else {
                        transcription_status_for_events
                            .set_text("Transcription complete · edit the text below");
                    }
                }
                Err(error) => {
                    auto_paste_for_events.set(false);
                    transcription_status_for_events
                        .set_text(&format!("Transcription failed: {error}"));
                }
            }
            update_record_button(
                &button_for_events,
                &model_ready_for_events,
                &capture_ready_for_events,
                &busy_for_events,
            );
        }

        gtk::glib::ControlFlow::Continue
    });

    root
}

fn refresh_model_status(entry: &gtk::Entry, label: &gtk::Label, save: bool) -> bool {
    let raw_path = entry.text();
    let trimmed_path = raw_path.trim();
    let path = (!trimmed_path.is_empty()).then(|| PathBuf::from(trimmed_path));
    let status = ModelStatus::from_path(path.clone());
    let mut message = status.message();

    if save {
        let config_result = match path {
            Some(path) => save_configured_path(&path),
            None => clear_configured_path(),
        };
        if let Err(error) = config_result {
            message.push_str(&format!(". Could not save this setting: {error}"));
        }
    }

    label.set_text(&message);
    matches!(status, ModelStatus::Ready(_))
}

fn update_record_button(
    button: &gtk::Button,
    model_ready: &Cell<bool>,
    capture_ready: &Cell<bool>,
    busy: &Cell<bool>,
) {
    button.set_sensitive(model_ready.get() && capture_ready.get() && !busy.get());
}

fn refresh_recording_history(list: &gtk::ListBox, status: &gtk::Label) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }

    let recordings = match list_recordings() {
        Ok(recordings) => recordings,
        Err(error) => {
            status.set_text(&format!("Could not read recording history: {error}"));
            return;
        }
    };
    if recordings.is_empty() {
        status.set_text("No recordings saved yet · audio stays in this app's data folder");
        return;
    }

    status.set_text("Newest first · recordings are stored locally");
    for (index, recording) in recordings.into_iter().enumerate() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let recorded_at = recording
            .modified
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let timestamp = gtk::glib::DateTime::from_unix_local(recorded_at)
            .and_then(|datetime| datetime.format("%Y-%m-%d %H:%M:%S"))
            .map(|formatted| formatted.to_string())
            .unwrap_or_else(|_| "Unknown time".to_owned());
        let label = gtk::Label::new(Some(&format!(
            "{} · {:.1}s",
            timestamp,
            recording.duration.as_secs_f64()
        )));
        label.set_halign(gtk::Align::Start);
        label.set_width_chars(21);
        row.append(&label);

        let media_file = gtk::MediaFile::for_filename(&recording.path);
        let playback_controls = gtk::MediaControls::new(Some(&media_file));
        playback_controls.set_hexpand(true);
        let status_for_playback = status.clone();
        media_file.connect_error_notify(move |media| {
            if let Some(error) = media.error() {
                status_for_playback.set_text(&format!("Could not play recording: {error}"));
            }
        });
        row.append(&playback_controls);

        let delete_button = gtk::Button::with_label("Delete");
        delete_button.set_tooltip_text(Some("Delete this saved audio recording"));
        let path_for_delete = recording.path;
        let media_for_delete = media_file.clone();
        let list_for_delete = list.clone();
        let status_for_delete = status.clone();
        delete_button.connect_clicked(move |_| {
            media_for_delete.pause();
            match delete_recording(&path_for_delete) {
                Ok(()) => refresh_recording_history(&list_for_delete, &status_for_delete),
                Err(error) => {
                    status_for_delete.set_text(&format!("Could not delete recording: {error}"))
                }
            }
        });
        row.append(&delete_button);
        list.append(&row);
        if index == 0 {
            label.set_tooltip_text(Some("Most recent recording"));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn start_recording(
    capture: Option<&PipewireCapture>,
    model_entry: &gtk::Entry,
    model_status: &gtk::Label,
    model_ready: &Cell<bool>,
    capture_ready: &Cell<bool>,
    busy: &Cell<bool>,
    recording: &Cell<bool>,
    auto_paste_pending: &Cell<bool>,
    microphone_status: &gtk::Label,
    button: &gtk::Button,
    from_global_shortcut: bool,
) -> bool {
    if busy.get() || !capture_ready.get() {
        return false;
    }
    if !refresh_model_status(model_entry, model_status, false) {
        model_ready.set(false);
        update_record_button(button, model_ready, capture_ready, busy);
        return false;
    }
    let Some(capture) = capture else {
        microphone_status.set_text("Microphone capture is unavailable");
        return false;
    };
    if let Err(error) = capture.start() {
        microphone_status.set_text(&format!("Microphone unavailable: {error}"));
        capture_ready.set(false);
        update_record_button(button, model_ready, capture_ready, busy);
        return false;
    }

    recording.set(true);
    auto_paste_pending.set(from_global_shortcut);
    if from_global_shortcut {
        button.set_label("Recording… press the global shortcut to stop");
        microphone_status.set_text("Microphone: recording from the global shortcut");
    } else {
        button.set_label("Recording… release to stop");
        microphone_status.set_text("Microphone: starting recording…");
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn stop_recording(
    capture: Option<&PipewireCapture>,
    recording: &Cell<bool>,
    auto_paste_pending: &Cell<bool>,
    busy: &Cell<bool>,
    button: &gtk::Button,
    transcription_status: &gtk::Label,
    microphone_status: &gtk::Label,
    model_ready: &Cell<bool>,
    capture_ready: &Cell<bool>,
) {
    if !recording.replace(false) {
        return;
    }
    let Some(capture) = capture else {
        auto_paste_pending.set(false);
        return;
    };

    busy.set(true);
    button.set_label("Transcribing…");
    transcription_status.set_text("Finishing recording…");
    microphone_status.set_text("Microphone: recording stopped");
    update_record_button(button, model_ready, capture_ready, busy);
    if let Err(error) = capture.stop() {
        auto_paste_pending.set(false);
        busy.set(false);
        transcription_status.set_text(&format!("Could not stop microphone capture: {error}"));
        update_record_button(button, model_ready, capture_ready, busy);
    }
}

#[allow(clippy::too_many_arguments)]
fn begin_transcription(
    samples: Vec<f32>,
    model_entry: &gtk::Entry,
    result_sender: &mpsc::Sender<TranscriptionOutcome>,
    status: &gtk::Label,
    spinner: &gtk::Spinner,
    busy: &Cell<bool>,
    button: &gtk::Button,
    model_ready: &Cell<bool>,
    capture_ready: &Cell<bool>,
    auto_paste_pending: &Cell<bool>,
) {
    if samples.len() < 4_000 {
        auto_paste_pending.set(false);
        busy.set(false);
        button.set_label("Hold to record");
        status.set_text("Recording was too short. Hold the button while speaking.");
        update_record_button(button, model_ready, capture_ready, busy);
        return;
    }

    busy.set(true);
    update_record_button(button, model_ready, capture_ready, busy);
    let model_path = PathBuf::from(model_entry.text().trim());
    status.set_text("Transcribing locally with the selected model · audio stays on this device");
    spinner.start();
    let result_sender = result_sender.clone();
    if let Err(error) = thread::Builder::new()
        .name("local-dictation-inference".to_owned())
        .spawn(move || {
            let recording = crate::audio::recording_history::save_recording(&samples)
                .map_err(|error| error.to_string());
            let transcript = transcribe_with_selected_model(&model_path, &samples);
            let _ = result_sender.send(TranscriptionOutcome {
                transcript,
                recording,
            });
        })
    {
        auto_paste_pending.set(false);
        spinner.stop();
        busy.set(false);
        button.set_label("Hold to record");
        status.set_text(&format!("Could not start local transcription: {error}"));
        update_record_button(button, model_ready, capture_ready, busy);
    }
}
