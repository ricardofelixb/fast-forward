use std::{fs, io, path::Path};

use tempfile::Builder;

/// Writes a file beside its destination, then publishes it atomically.
///
/// If `replace` is false, an existing destination is left alone. On Unix, new
/// files respect the umask and replacements keep the existing permissions.
///
/// # Errors
/// Returns an error if staging, writing, or publishing the file fails.
pub fn write_atomic<T, E: From<io::Error>>(
    path: &Path,
    replace: bool,
    write: impl FnOnce(&mut fs::File) -> Result<T, E>,
) -> Result<T, E> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let builder = Builder::new();
    #[cfg(unix)]
    let (builder, permissions) = {
        use std::os::unix::fs::PermissionsExt;

        let mut builder = builder;
        let permissions = if replace {
            match fs::metadata(path) {
                Ok(metadata) => Some(metadata.permissions()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
            }
        } else {
            None
        };
        if permissions.is_none() {
            builder.permissions(fs::Permissions::from_mode(0o666));
        }
        (builder, permissions)
    };
    let mut staged = builder.tempfile_in(parent.unwrap_or_else(|| Path::new(".")))?;
    let result = write(staged.as_file_mut())?;
    #[cfg(unix)]
    if let Some(permissions) = permissions {
        // Keep the staging file private until its contents are ready.
        staged.as_file().set_permissions(permissions)?;
    }
    if replace {
        staged.persist(path)
    } else {
        staged.persist_noclobber(path)
    }
    .map_err(|error| error.error)?;
    Ok(result)
}
