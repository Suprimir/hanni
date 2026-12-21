//! Desktop composition. The UI consumes Hanni values, not parser objects.

pub mod addons;
pub mod catalog;
mod epub;
pub mod layout;

use hanni_core::{MetadataReader, Preview, PreviewError, preview};
use std::{ffi::OsStr, fs::File, path::Path, process::Command};

/// Workers communicate over pipes. A Windows GUI process has no console
/// for them to inherit, so prevent Windows from allocating one per worker.
pub fn helper_command(program: impl AsRef<OsStr>) -> Command {
    let command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        let mut command = command;
        command.creation_flags(DETACHED_PROCESS);
        command
    }
    #[cfg(not(windows))]
    command
}

/// Blocking operation for a desktop worker. Opens the source read-only.
pub fn preview_file(path: &Path) -> Result<Preview, PreviewError> {
    let mut file = File::open(path).map_err(|_| PreviewError::Unreadable)?;
    let name = path.file_name().ok_or(PreviewError::Unreadable)?;
    preview(&metadata_reader(), &mut file, &name.to_string_lossy())
}

fn metadata_reader() -> impl MetadataReader {
    epub::EpubReader
}

#[cfg(test)]
mod tests;
