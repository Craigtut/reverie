//! Only verified files become visible to a decoder. A retry reuses completed files.
mod transfer;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

#[cfg(target_vendor = "apple")]
const BASE: &str = "https://huggingface.co/FluidInference/cohere-transcribe-2.0-nano-coreml/resolve/e7abe35295a4d6e7cea3d8c81655f7223f10b31f/q8";
#[cfg(not(target_vendor = "apple"))]
const BASE: &str = "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11";
#[cfg(target_vendor = "apple")]
const MANIFEST: &str = include_str!("coreml.tsv");
#[cfg(not(target_vendor = "apple"))]
const MANIFEST: &str = include_str!("gguf.tsv");

struct Asset {
    name: &'static str,
    size: u64,
    hash: &'static str,
}

fn assets() -> impl Iterator<Item = Asset> {
    MANIFEST.lines().map(|line| {
        let mut fields = line.split('\t');
        let hash = fields.next().unwrap();
        let size = fields.next().unwrap().parse().unwrap();
        let name = fields.next().unwrap();
        Asset { name, size, hash }
    })
}

pub(crate) fn size() -> u64 {
    assets().map(|a| a.size).sum()
}
pub(super) fn complete(dir: &Path) -> bool {
    assets().all(|a| dir.join(a.name).metadata().is_ok_and(|m| m.len() == a.size))
}

impl Asset {
    fn verify(
        &self,
        input: impl Read,
        mut progress: impl FnMut(u64) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut hash = Sha256::new();
        let mut buf = [0; 65536];
        let mut remaining = self.size;
        let mut reader = input.take(self.size + 1);
        loop {
            progress(self.size - remaining)?;
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if n as u64 > remaining {
                return Err(io::Error::other("Speech model too large"));
            }
            remaining -= n as u64;
            hash.update(&buf[..n]);
        }
        if remaining != 0 || format!("{:x}", hash.finalize()) != self.hash {
            return Err(io::Error::other("Speech model verification failed"));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(super) enum Failure {
    Network,
    Local(String),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Local(format!("Couldn't install speech model. {error}"))
    }
}

pub(super) fn ensure(
    dir: &Path,
    download: bool,
    mut report: impl FnMut(u64),
    cancelled: impl Fn() -> bool,
) -> Result<(), Failure> {
    let check = || {
        if cancelled() {
            Err(io::Error::other("Download cancelled."))
        } else {
            Ok(())
        }
    };
    let mut completed = 0;
    for asset in assets() {
        if File::open(dir.join(asset.name))
            .and_then(|file| asset.verify(file, |_| check()))
            .is_ok()
        {
            completed += asset.size;
            continue;
        }
        check()?;
        if !download {
            return Err(Failure::Local(
                "Speech files are missing or damaged. Retry to download them.".into(),
            ));
        }
        let mut last = None;
        asset.download(dir, |received| {
            check()?;
            if last.is_none_or(|prior| received >= prior + 1_000_000) {
                report(completed + received);
                last = Some(received);
            }
            Ok(())
        })?;
        completed += asset.size;
        report(completed);
    }
    Ok(())
}
