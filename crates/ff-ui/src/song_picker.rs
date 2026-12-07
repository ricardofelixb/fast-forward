//! The native picker only returns a path; the app owns the session edit.

use std::{env, fmt::Debug, fs, io, path::PathBuf, thread};

/// Which song file to ask for.
#[derive(Debug, PartialEq, Eq)]
pub enum SongPickerRequest {
    /// Choose an existing song.
    Open,
    /// Choose where to save an untitled song.
    Save {
        /// Suggested filename including the extension.
        filename: String,
    },
}

/// Deliver a selected path, cancellation (`Ok(None)`), or an error to the app.
pub type SongPickerCompletion = Box<dyn FnOnce(io::Result<Option<PathBuf>>) + Send>;

/// Supplies song filenames without waiting on the UI thread.
pub trait SongPicker: Debug + Send {
    /// Start a picker and call `complete` with its result.
    ///
    /// # Errors
    /// Returns an error if the picker could not be started.
    fn pick(&self, request: SongPickerRequest, complete: SongPickerCompletion) -> io::Result<()>;
}

#[derive(Debug)]
pub(crate) struct NativeSongPicker;

impl SongPicker for NativeSongPicker {
    fn pick(&self, request: SongPickerRequest, complete: SongPickerCompletion) -> io::Result<()> {
        thread::Builder::new()
            .name("song-picker".into())
            .spawn(move || complete(pick_file(request)))?;
        Ok(())
    }
}

fn pick_file(request: SongPickerRequest) -> io::Result<Option<PathBuf>> {
    #[cfg(unix)]
    let xdg_music = xdg_user::music().ok().flatten();
    #[cfg(not(unix))]
    let xdg_music: Option<PathBuf> = None;
    let music = xdg_music
        .or_else(|| env::home_dir().map(|home| home.join("Music")))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home directory"))?;
    let folder = music.join("Fast Forward");
    fs::create_dir_all(&folder)?;
    let dialog = rfd::FileDialog::new()
        .set_directory(folder)
        .add_filter("Fast Forward songs", &["ffp"]);
    Ok(match request {
        SongPickerRequest::Open => dialog.set_title("Open Song").pick_file(),
        SongPickerRequest::Save { filename } => dialog
            .set_title("Save Song")
            .set_file_name(filename)
            .save_file(),
    })
}
