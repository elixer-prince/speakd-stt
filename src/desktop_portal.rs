use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use ashpd::desktop::remote_desktop::{DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions};
use ashpd::enumflags2::BitFlags;
use futures_util::StreamExt;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use tokio::runtime::Builder;
use tokio::sync::mpsc as async_mpsc;

const SHORTCUT_ID: &str = "toggle-dictation";
const CONTROL_LEFT_KEYSYM: i32 = 0xffe3;
const V_KEYSYM: i32 = 0x0076;

#[derive(Debug)]
pub enum PortalEvent {
    ShortcutReady(String),
    ShortcutUnavailable(String),
    ShortcutConfigurationFinished(Result<String, String>),
    ToggleRecording,
    PasteFinished(Result<(), String>),
}

enum PortalCommand {
    ConfigureShortcut,
    Paste,
}

pub struct PortalService {
    event_receiver: Receiver<PortalEvent>,
    command_sender: async_mpsc::UnboundedSender<PortalCommand>,
}

impl PortalService {
    pub fn start() -> Self {
        let (event_sender, event_receiver) = mpsc::channel();
        let (command_sender, command_receiver) = async_mpsc::unbounded_channel();
        let event_sender_for_worker = event_sender.clone();

        let spawn_result = thread::Builder::new()
            .name("desktop-portal-service".to_owned())
            .spawn(
                move || match Builder::new_multi_thread().enable_all().build() {
                    Ok(runtime) => runtime.block_on(run_portal_service(
                        event_sender_for_worker,
                        command_receiver,
                    )),
                    Err(error) => {
                        let _ = event_sender_for_worker.send(PortalEvent::ShortcutUnavailable(
                            format!("Could not start desktop portal support: {error}"),
                        ));
                    }
                },
            );

        if let Err(error) = spawn_result {
            let _ = event_sender.send(PortalEvent::ShortcutUnavailable(format!(
                "Could not start desktop portal support: {error}"
            )));
        }

        Self {
            event_receiver,
            command_sender,
        }
    }

    pub fn try_recv(&self) -> Result<PortalEvent, TryRecvError> {
        self.event_receiver.try_recv()
    }

    pub fn paste_into_focused_app(&self) -> Result<(), String> {
        self.command_sender
            .send(PortalCommand::Paste)
            .map_err(|_| "Desktop portal support is unavailable".to_owned())
    }

    pub fn configure_shortcut(&self) -> Result<(), String> {
        self.command_sender
            .send(PortalCommand::ConfigureShortcut)
            .map_err(|_| "Desktop portal support is unavailable".to_owned())
    }
}

async fn run_portal_service(
    event_sender: mpsc::Sender<PortalEvent>,
    mut commands: async_mpsc::UnboundedReceiver<PortalCommand>,
) {
    let mut remote_session = None;
    let portal_and_session = register_global_shortcut().await;

    let (portal, shortcut_session, trigger_description) = match portal_and_session {
        Ok(portal_and_session) => portal_and_session,
        Err(error) => {
            let _ = event_sender.send(PortalEvent::ShortcutUnavailable(error));
            while let Some(command) = commands.recv().await {
                process_command(command, None, &mut remote_session, &event_sender).await;
            }
            return;
        }
    };

    let mut activated = match portal.receive_activated().await {
        Ok(activated) => activated,
        Err(error) => {
            let _ = event_sender.send(PortalEvent::ShortcutUnavailable(format!(
                "Could not listen for the global shortcut: {error}"
            )));
            while let Some(command) = commands.recv().await {
                process_command(command, None, &mut remote_session, &event_sender).await;
            }
            return;
        }
    };

    let _ = event_sender.send(PortalEvent::ShortcutReady(trigger_description));

    loop {
        tokio::select! {
            Some(command) = commands.recv() => {
                process_command(
                    command,
                    Some((&portal, &shortcut_session)),
                    &mut remote_session,
                    &event_sender,
                ).await;
            }
            Some(activation) = activated.next() => {
                if activation.shortcut_id() == SHORTCUT_ID {
                    let _ = event_sender.send(PortalEvent::ToggleRecording);
                }
            }
            else => break,
        }
    }
}

async fn register_global_shortcut() -> Result<
    (
        GlobalShortcuts,
        ashpd::desktop::Session<GlobalShortcuts>,
        String,
    ),
    String,
> {
    let portal = GlobalShortcuts::new()
        .await
        .map_err(|error| format!("Global shortcuts are unavailable: {error}"))?;
    let session = portal
        .create_session(Default::default())
        .await
        .map_err(|error| format!("Could not create a global shortcut session: {error}"))?;
    let shortcut = NewShortcut::new(SHORTCUT_ID, "Start or stop local dictation")
        .preferred_trigger(Some("CTRL+ALT+space"));
    let bound_shortcuts = portal
        .bind_shortcuts(&session, &[shortcut], None, Default::default())
        .await
        .map_err(|error| format!("Could not register the global shortcut: {error}"))?
        .response()
        .map_err(|error| format!("Global shortcut permission was not granted: {error}"))?;
    let bound_shortcut = bound_shortcuts
        .shortcuts()
        .iter()
        .find(|shortcut| shortcut.id() == SHORTCUT_ID)
        .ok_or_else(|| "The desktop did not bind the global shortcut".to_owned())?;
    let trigger_description = match bound_shortcut.trigger_description().trim() {
        "" => "the desktop-assigned shortcut (check system settings)".to_owned(),
        description => description.to_owned(),
    };

    Ok((portal, session, trigger_description))
}

async fn process_command(
    command: PortalCommand,
    shortcut_context: Option<(&GlobalShortcuts, &ashpd::desktop::Session<GlobalShortcuts>)>,
    remote_session: &mut Option<(RemoteDesktop, ashpd::desktop::Session<RemoteDesktop>)>,
    event_sender: &mpsc::Sender<PortalEvent>,
) {
    match command {
        PortalCommand::ConfigureShortcut => {
            let result = match shortcut_context {
                Some((portal, session)) => configure_shortcut(portal, session).await,
                None => Err("Global shortcut portal support is unavailable".to_owned()),
            };
            let _ = event_sender.send(PortalEvent::ShortcutConfigurationFinished(result));
        }
        PortalCommand::Paste => {
            let result = paste_into_focused_app(remote_session).await;
            let _ = event_sender.send(PortalEvent::PasteFinished(result));
        }
    }
}

async fn configure_shortcut(
    portal: &GlobalShortcuts,
    session: &ashpd::desktop::Session<GlobalShortcuts>,
) -> Result<String, String> {
    portal
        .configure_shortcuts(session, None, Default::default())
        .await
        .map_err(|error| format!("Could not open the desktop shortcut settings: {error}"))?;

    let shortcuts = portal
        .list_shortcuts(session, Default::default())
        .await
        .map_err(|error| format!("Could not read the shortcut assignment: {error}"))?
        .response()
        .map_err(|error| format!("Could not read the shortcut assignment: {error}"))?;
    let trigger = shortcuts
        .shortcuts()
        .iter()
        .find(|shortcut| shortcut.id() == SHORTCUT_ID)
        .map(|shortcut| shortcut.trigger_description().trim())
        .filter(|trigger| !trigger.is_empty())
        .ok_or_else(|| "The desktop did not report the updated shortcut".to_owned())?;

    Ok(trigger.to_owned())
}

async fn paste_into_focused_app(
    remote_session: &mut Option<(RemoteDesktop, ashpd::desktop::Session<RemoteDesktop>)>,
) -> Result<(), String> {
    if remote_session.is_none() {
        let portal = RemoteDesktop::new()
            .await
            .map_err(|error| format!("Desktop keyboard input is unavailable: {error}"))?;
        let session = portal
            .create_session(Default::default())
            .await
            .map_err(|error| format!("Could not create a paste permission session: {error}"))?;
        portal
            .select_devices(
                &session,
                SelectDevicesOptions::default().set_devices(BitFlags::from(DeviceType::Keyboard)),
            )
            .await
            .map_err(|error| format!("Could not request keyboard permission: {error}"))?
            .response()
            .map_err(|error| format!("Keyboard permission was denied: {error}"))?;
        let selected = portal
            .start(&session, None, Default::default())
            .await
            .map_err(|error| format!("Could not start desktop keyboard input: {error}"))?
            .response()
            .map_err(|error| format!("Auto-paste permission was denied: {error}"))?;
        if !selected.devices().contains(DeviceType::Keyboard) {
            return Err("The desktop did not grant keyboard input".to_owned());
        }
        *remote_session = Some((portal, session));
    }

    let (portal, session) = remote_session
        .as_ref()
        .ok_or_else(|| "Desktop keyboard input is unavailable".to_owned())?;
    portal
        .notify_keyboard_keysym(
            session,
            CONTROL_LEFT_KEYSYM,
            KeyState::Pressed,
            Default::default(),
        )
        .await
        .map_err(|error| format!("Could not press the paste shortcut: {error}"))?;

    let key_result = async {
        portal
            .notify_keyboard_keysym(session, V_KEYSYM, KeyState::Pressed, Default::default())
            .await?;
        portal
            .notify_keyboard_keysym(session, V_KEYSYM, KeyState::Released, Default::default())
            .await
    }
    .await;
    let release_result = portal
        .notify_keyboard_keysym(
            session,
            CONTROL_LEFT_KEYSYM,
            KeyState::Released,
            Default::default(),
        )
        .await;

    key_result.map_err(|error| format!("Could not send the paste shortcut: {error}"))?;
    release_result.map_err(|error| format!("Could not release the paste shortcut: {error}"))
}

pub fn paste_feedback(result: &Result<(), String>) -> String {
    match result {
        Ok(()) => "Transcript pasted into the focused app".to_owned(),
        Err(error) => {
            format!("Transcript copied; auto-paste unavailable ({error}). Paste manually.")
        }
    }
}

pub fn shortcut_configuration_feedback(result: &Result<String, String>) -> String {
    match result {
        Ok(trigger) => format!("Global shortcut updated: {trigger} toggles dictation"),
        Err(error) => format!(
            "Could not configure the global shortcut: {error}. The in-app record control remains available; try the desktop's shortcut settings."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{paste_feedback, shortcut_configuration_feedback};

    #[test]
    fn successful_portal_input_reports_paste() {
        assert_eq!(
            paste_feedback(&Ok(())),
            "Transcript pasted into the focused app"
        );
    }

    #[test]
    fn denied_or_unavailable_portal_keeps_manual_paste_guidance() {
        let message = paste_feedback(&Err("permission denied".to_owned()));
        assert!(message.contains("Transcript copied"));
        assert!(message.contains("Paste manually"));
    }

    #[test]
    fn shortcut_update_reports_the_desktop_binding() {
        assert_eq!(
            shortcut_configuration_feedback(&Ok("Ctrl+Alt+Space".to_owned())),
            "Global shortcut updated: Ctrl+Alt+Space toggles dictation"
        );
    }

    #[test]
    fn shortcut_configuration_failure_keeps_the_app_control_available() {
        let message = shortcut_configuration_feedback(&Err("portal version 1".to_owned()));
        assert!(message.contains("portal version 1"));
        assert!(message.contains("in-app record control remains available"));
        assert!(message.contains("desktop's shortcut settings"));
    }
}
