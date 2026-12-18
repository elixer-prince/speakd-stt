use std::env;
use std::io;
use std::path::PathBuf;

const APP_DATA_DIRECTORY: &str = "fedora-offline-dictation";

pub fn app_data_directory() -> io::Result<PathBuf> {
    let data_directory = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .ok_or_else(|| io::Error::other("could not determine the user data directory"))?;

    Ok(data_directory.join(APP_DATA_DIRECTORY))
}
