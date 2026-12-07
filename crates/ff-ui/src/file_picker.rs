//! The native picker only returns a path; the app owns the session edit.

use std::{fmt::Debug, fs, io, path::PathBuf, thread};

use ff_engine::music_folder;

/// Which file to ask for.
#[derive(Debug, PartialEq, Eq)]
pub enum FilePickerRequest {
    /// Choose an existing song.
    Open,
    /// Choose where to save an untitled song.
    Save {
        /// Suggested filename including the extension.
        filename: String,
    },
    /// Choose an audio file to import.
    ImportAudio,
}

/// Deliver a selected path, cancellation (`Ok(None)`), or an error to the app.
pub type FilePickerCompletion = Box<dyn FnOnce(io::Result<Option<PathBuf>>) + Send>;

/// Supplies filenames without waiting on the UI thread.
pub trait FilePicker: Debug + Send {
    /// Start a picker and call `complete` with its result.
    ///
    /// # Errors
    /// Returns an error if the picker could not be started.
    fn pick(&self, request: FilePickerRequest, complete: FilePickerCompletion) -> io::Result<()>;
}

#[derive(Debug)]
pub(crate) struct NativeFilePicker;

impl FilePicker for NativeFilePicker {
    fn pick(&self, request: FilePickerRequest, complete: FilePickerCompletion) -> io::Result<()> {
        thread::Builder::new()
            .name("file-picker".into())
            .spawn(move || complete(pick_file(request)))?;
        Ok(())
    }
}

fn pick_file(request: FilePickerRequest) -> io::Result<Option<PathBuf>> {
    let dialog = rfd::FileDialog::new();
    let (dialog, save) = match request {
        FilePickerRequest::Open => (dialog.set_title("Open Song"), false),
        FilePickerRequest::Save { filename } => {
            (dialog.set_title("Save Song").set_file_name(filename), true)
        }
        FilePickerRequest::ImportAudio => {
            return Ok(dialog
                .set_title("Import Audio")
                .add_filter("Audio files", &["wav", "flac", "mp3", "ogg", "oga"])
                .pick_file());
        }
    };
    let folder = music_folder()?;
    fs::create_dir_all(&folder)?;
    let dialog = dialog
        .set_directory(folder)
        .add_filter("Fast Forward songs", &["ffp"]);
    Ok(if save {
        dialog.save_file()
    } else {
        dialog.pick_file()
    })
}
