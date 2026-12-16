//! Resolve packaged renderers on each platform, or a local Cargo build.
//! Never search PATH or the book's directory.
use std::path::PathBuf;

pub(super) fn renderer(name: &str, built: Option<&str>) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let installed = dir.join(&file);
    if installed.is_file() {
        return Some(installed);
    }
    let root = if dir.ends_with("deps") {
        dir.parent()?
    } else {
        dir
    };
    let sibling = root.join(file);
    if sibling.is_file() {
        return Some(sibling);
    }
    built
        .map(PathBuf::from)
        .filter(|p| p.starts_with(root.join("build")) && p.is_file())
}

pub fn layout() -> Option<PathBuf> {
    renderer("hanni-layout", option_env!("HANNI_PUBLISHER_BUILD"))
}
