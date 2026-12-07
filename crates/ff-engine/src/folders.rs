use std::{env, io, path::PathBuf};

/// The default folder for songs and personal sounds. Does not create it.
///
/// # Errors
/// Returns an error when neither XDG Music nor the home directory is known.
pub fn music_folder() -> io::Result<PathBuf> {
    #[cfg(unix)]
    let xdg_music = xdg_user::music().ok().flatten();
    #[cfg(not(unix))]
    let xdg_music: Option<PathBuf> = None;
    xdg_music
        .or_else(|| env::home_dir().map(|home| home.join("Music")))
        .map(|music| music.join("Fast Forward"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home directory"))
}
