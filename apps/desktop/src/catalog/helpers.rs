//! Resolve packaged helpers on each platform, or a local Cargo build.
//! Never search PATH or the book's directory.
use std::path::{Path, PathBuf};

fn profile_dir(dir: &Path) -> Option<&Path> {
    if dir.ends_with("deps") {
        return dir.parent();
    }
    // Cargo 1.100 puts tests in build/hanni-desktop/<hash>/out.
    if dir.ends_with("out")
        && let Some(hash) = dir.parent()
        && let Some(id) = hash.file_name().and_then(|s| s.to_str())
        && id.len() == 16
        && id.bytes().all(|b| b.is_ascii_hexdigit())
        && let Some(package) = hash.parent()
        && package.ends_with("build/hanni-desktop")
    {
        return package.parent()?.parent();
    }
    Some(dir)
}

pub(super) fn executable(name: &str, built: Option<&str>) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let installed = dir.join(&file);
    if installed.is_file() {
        return Some(installed);
    }
    let root = profile_dir(dir)?;
    let sibling = root.join(file);
    if sibling.is_file() {
        return Some(sibling);
    }
    built
        .map(PathBuf::from)
        .filter(|p| p.starts_with(root.join("build")) && p.is_file())
}

pub fn layout() -> Option<PathBuf> {
    executable("hanni-layout", option_env!("HANNI_PUBLISHER_BUILD"))
}
