//! Keep the catalog worker free while the isolated Qt window is running.
use crate::{Job, State, reader::Request};
use hanni_desktop::catalog::publisher::Publisher;
use rune::{AppHandle, LiveRegion};
use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc::Sender,
};

fn helper() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let installed = exe.with_file_name("hanni-publisher");
    if installed.is_file() {
        return Some(installed);
    }
    option_env!("HANNI_PUBLISHER_BUILD")
        .map(PathBuf::from)
        .filter(|p| p.starts_with(exe.with_file_name("build")) && p.is_file())
}
fn run(book: Publisher, title: String, jobs: Sender<Job>) -> Result<(), String> {
    let missing = "Publisher layout needs hanni-publisher and Qt 6 WebEngine. Use Read in Hanni for adjustable text.";
    let mut child = Command::new(helper().ok_or(missing)?)
        .env_remove("QTWEBENGINE_REMOTE_DEBUGGING")
        .env_remove("QTWEBENGINE_DISABLE_SANDBOX")
        .env(
            "QTWEBENGINE_CHROMIUM_FLAGS",
            "--disable-background-networking --disable-component-update --disable-breakpad",
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| missing)?;
    // Keep stdin open: EOF tells the child that the library has exited.
    if let Err(e) = book.stream(&title, child.stdin.as_mut().unwrap()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e.to_string());
    }
    for line in BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
    {
        let Ok(values) = line
            .split_whitespace()
            .map(str::parse::<i32>)
            .collect::<Result<Vec<_>, _>>()
        else {
            continue;
        };
        if let Ok(pos) = values.try_into() {
            let _ = jobs.send(Job::Read(Request::SavePublisher(book.key.clone(), pos)));
        }
    }
    if !child.wait().is_ok_and(|s| s.success()) {
        return Err(missing.into());
    }
    Ok(())
}
pub fn launch(
    book: Result<Publisher, String>,
    title: String,
    jobs: Sender<Job>,
    ui: AppHandle<State>,
) {
    std::thread::spawn(move || {
        let result = book.and_then(|book| run(book, title, jobs));
        ui.update(move |s, tx| {
            s.publisher_open = false;
            if let Err(message) = result {
                tx.announce(message.clone(), LiveRegion::Assertive);
                s.status = message;
            } else if s.status == "Publisher layout open" {
                s.status.clear()
            }
            tx.instant();
        });
    });
}
