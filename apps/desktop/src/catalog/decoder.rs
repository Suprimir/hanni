//! One-shot decoders receive bytes over pipes, never the source path.
use super::{Error, Result};
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
};

pub(super) enum Decoder {
    Kindle,
    Document,
}
impl Decoder {
    pub(super) fn decode(
        &self,
        bytes: &[u8],
        action: &str,
        header: &[u8],
        limit: u64,
    ) -> Result<Vec<u8>> {
        let exe = std::env::current_exe()?;
        let (name, missing, invalid) = match self {
            Self::Kindle => ("hanni-kindle-book", Error::Decoder, Error::Mobipocket),
            Self::Document => ("hanni-document", Error::DocumentEngine, Error::Document),
        };
        let binary = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let mut dir = exe.parent().ok_or(Error::Invalid)?;
        if dir.ends_with("deps") && !dir.join(&binary).is_file() {
            dir = dir.parent().ok_or(Error::Invalid)?;
        }
        let mut child = Command::new(dir.join(&binary))
            .arg(action)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| missing)?;
        let mut result = Vec::new();
        let transfer = (|| -> std::io::Result<()> {
            let mut input = child.stdin.take().unwrap();
            input.write_all(header)?;
            input.write_all(bytes)?;
            drop(input);
            child
                .stdout
                .take()
                .unwrap()
                .take(limit + 1)
                .read_to_end(&mut result)?;
            Ok(())
        })();
        if transfer.is_err() || result.len() as u64 > limit {
            let _ = child.kill();
        }
        if !child.wait()?.success()
            || transfer.is_err()
            || result.is_empty()
            || result.len() as u64 > limit
        {
            return Err(invalid);
        }
        Ok(result)
    }
}
