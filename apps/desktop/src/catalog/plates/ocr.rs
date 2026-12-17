//! Optional local Tesseract OCR for scanned pages. The engine runs offline on stdin/stdout
//! with no files; its output is parsed as TSV and never executed.
use super::super::{Error, Result};
use super::{
    raster::{Raster, rotate, skew},
    text::Word,
};
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(120);
const OUTPUT: u64 = 16 << 20;

fn missing(what: &str) -> Error {
    Error::Ocr(what.to_string())
}

fn engine() -> Command {
    let mut cmd = crate::helper_command("tesseract");
    if std::env::var_os("TESSDATA_PREFIX").is_none()
        && let Ok(exe) = std::env::current_exe()
    {
        let data = exe.with_file_name("tessdata");
        if data.is_dir() {
            cmd.env("TESSDATA_PREFIX", data);
        }
    }
    cmd
}

/// Fail early unless Tesseract runs and has every requested language pack.
pub fn ensure(languages: &str) -> Result<()> {
    let out = engine()
        .arg("--list-langs")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| missing("tesseract is not installed"))?;
    let listing = String::from_utf8_lossy(&out.stdout);
    for lang in languages.split('+') {
        if !listing.lines().any(|l| l.trim() == lang) {
            return Err(missing(&format!("language data {lang} is not installed")));
        }
    }
    Ok(())
}

/// Parse Tesseract TSV into words at or above the confidence threshold.
pub fn parse(tsv: &str, min_conf: f32) -> Vec<Word> {
    tsv.lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 12 || f[0] != "5" {
                return None;
            }
            let conf: f32 = f[10].parse().ok()?;
            let text = f[11..].join(" ");
            let text = text.trim();
            if conf < min_conf || text.is_empty() {
                return None;
            }
            let n = |i: usize| f[i].parse::<f64>().ok();
            Some(Word {
                x: n(6)?,
                y: n(7)?,
                w: n(8)?,
                h: n(9)?,
                text: text.to_string(),
            })
        })
        .collect()
}

/// Deskew the page and recognize it. Returns words in pixels of the straightened image
/// together with that image's height.
pub fn recognize(
    page: &Raster,
    languages: &str,
    min_conf: f32,
    cancel: &AtomicBool,
) -> Result<(f64, Vec<Word>)> {
    let gray = page.to_gray();
    let straight = rotate(&gray, skew(&gray));
    let (png, _) = straight.encode_png()?;
    let mut child = engine()
        .args([
            "stdin",
            "stdout",
            "-l",
            languages,
            "--psm",
            "3",
            "-c",
            "tessedit_create_tsv=1",
        ])
        .env("OMP_THREAD_LIMIT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| missing("tesseract is not installed"))?;
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let writer = thread::spawn(move || {
        let _ = stdin.write_all(&png);
    });
    let reader = thread::spawn(move || {
        let mut out = Vec::new();
        let _ = (&mut stdout).take(OUTPUT).read_to_end(&mut out);
        out
    });
    let start = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Relaxed) || start.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            let _ = writer.join();
            let _ = reader.join();
            return Err(if cancel.load(Ordering::Relaxed) {
                Error::Cancelled
            } else {
                missing("recognition timed out")
            });
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Err(e) => return Err(e.into()),
        }
    };
    let _ = writer.join();
    let out = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(missing("recognition failed"));
    }
    Ok((
        f64::from(straight.h),
        parse(&String::from_utf8_lossy(&out), min_conf),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_filters_by_confidence() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
1\t1\t0\t0\t0\t0\t0\t0\t100\t100\t-1\t\n\
5\t1\t1\t1\t1\t1\t10\t20\t30\t12\t93.5\thola\n\
5\t1\t1\t1\t1\t2\t50\t20\t30\t12\t12.0\tnoise\n\
5\t1\t1\t1\t1\t3\t90\t20\t30\t12\t80\t \n";
        let words = parse(tsv, 40.0);
        assert_eq!(words.len(), 1);
        assert_eq!(
            (words[0].text.as_str(), words[0].x, words[0].h),
            ("hola", 10.0, 12.0)
        );
        assert_eq!(parse(tsv, 0.0).len(), 2);
    }
}
