use adw::prelude::*;
use adw::Application;

const APP_ID: &str = "io.github.whisprclone.LocalDictation";

pub fn run() {
    let application = Application::builder().application_id(APP_ID).build();
    let _hold_guard = application.hold();
    application.connect_activate(build_ui);
    application.run();
}

fn build_ui(application: &Application) {
    if let Some(window) = application.windows().into_iter().next() {
        window.present();
        return;
    }

    let window = adw::ApplicationWindow::builder()
        .application(application)
        .title("Local Dictation")
        .default_width(680)
        .default_height(620)
        .build();

    window.connect_close_request(|window| {
        window.hide();
        gtk::glib::Propagation::Stop
    });
    window.set_content(Some(&crate::ui::dictation_view::build(application)));
    window.present();
}
