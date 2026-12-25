//! An interrupted model transfer can span network changes or app launches.
//! A partial file is never trusted, even if it already has the expected length.
use super::{Asset, BASE, Failure};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    time::Duration,
};

impl Asset {
    fn response_start(
        &self,
        offset: u64,
        status: u16,
        range: Option<&str>,
    ) -> Result<u64, Failure> {
        match status {
            // A server may ignore Range and send the entire file.
            200 => Ok(0),
            206 if range
                == Some(format!("bytes {offset}-{}/{}", self.size - 1, self.size).as_str()) =>
            {
                Ok(offset)
            }
            _ => Err(Failure::Local(
                "Unexpected speech model response. Retry the download.".into(),
            )),
        }
    }

    pub(super) fn download(
        &self,
        dir: &Path,
        mut progress: impl FnMut(u64) -> io::Result<()>,
    ) -> Result<(), Failure> {
        let path = dir.join(self.name);
        fs::create_dir_all(path.parent().unwrap())?;
        let temp = path.with_extension("part");
        let offset = temp.metadata().map_or(0, |m| m.len());
        if offset == self.size {
            return self.publish(&temp, &path, progress);
        }
        let offset = if offset < self.size { offset } else { 0 };
        progress(offset)?;
        let mut request = ureq::get(format!("{BASE}/{}", self.name))
            .config()
            .https_only(true)
            .timeout_per_read(Some(Duration::from_secs(30)))
            .timeout_global(Some(Duration::from_secs(900)))
            .build();
        if offset > 0 {
            request = request.header("Range", format!("bytes={offset}-"));
        }
        let mut response = request.call().map_err(|_| Failure::Network)?;
        let start = self.response_start(
            offset,
            response.status().as_u16(),
            response
                .headers()
                .get("content-range")
                .and_then(|h| h.to_str().ok()),
        )?;
        self.receive(&temp, start, response.body_mut().as_reader(), &mut progress)?;
        self.publish(&temp, &path, progress)
    }

    fn receive(
        &self,
        temp: &Path,
        mut received: u64,
        mut input: impl Read,
        mut progress: impl FnMut(u64) -> io::Result<()>,
    ) -> Result<(), Failure> {
        let mut output = if received == 0 {
            File::create(temp)?
        } else {
            File::options().append(true).open(temp)?
        };
        let mut buf = [0; 65536];
        loop {
            progress(received)?;
            let n = input.read(&mut buf).map_err(|_| Failure::Network)?;
            if n == 0 {
                return if received == self.size {
                    Ok(())
                } else {
                    Err(Failure::Network)
                };
            }
            received += n as u64;
            if received > self.size {
                drop(output);
                fs::remove_file(temp)?;
                return Err(Failure::Local("Speech model too large.".into()));
            }
            output.write_all(&buf[..n])?;
        }
    }

    fn publish(
        &self,
        temp: &Path,
        path: &Path,
        mut progress: impl FnMut(u64) -> io::Result<()>,
    ) -> Result<(), Failure> {
        let result = self.verify(File::open(temp)?, |_| progress(self.size));
        if let Err(error) = result {
            let _ = fs::remove_file(temp);
            return Err(error.into());
        }
        fs::rename(temp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ASSET: Asset = Asset {
        name: "model.bin",
        size: 3,
        hash: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };

    #[test]
    fn interrupted_transfer_resumes_and_checks_the_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let temp = dir.path().join("model.part");
        let path = dir.path().join(ASSET.name);
        assert!(matches!(
            ASSET.receive(&temp, 0, &b"ab"[..], |_| Ok(())),
            Err(Failure::Network)
        ));
        assert_eq!(fs::read(&temp).unwrap(), b"ab");
        assert!(!path.exists());
        let start = ASSET.response_start(2, 206, Some("bytes 2-2/3")).unwrap();
        ASSET.receive(&temp, start, &b"c"[..], |_| Ok(())).unwrap();
        assert!(!path.exists());
        // Simulate a restart after the last write but before publication.
        ASSET.download(dir.path(), |_| Ok(())).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"abc");
        assert!(!temp.exists());
    }

    #[test]
    fn reject_wrong_ranges_and_restart_when_server_ignores_range() {
        let dir = tempfile::tempdir().unwrap();
        let temp = dir.path().join("model.part");
        fs::write(&temp, b"ab").unwrap();
        for range in [None, Some("bytes 0-2/3"), Some("bytes 2-2/4")] {
            assert!(ASSET.response_start(2, 206, range).is_err());
        }
        let start = ASSET.response_start(2, 200, None).unwrap();
        ASSET
            .receive(&temp, start, &b"abc"[..], |_| Ok(()))
            .unwrap();
        assert_eq!(fs::read(temp).unwrap(), b"abc");
    }

    #[test]
    fn corrupt_oversized_and_cancelled_transfers_are_never_published() {
        let dir = tempfile::tempdir().unwrap();
        let temp = dir.path().join("model.part");
        let path = dir.path().join(ASSET.name);
        fs::write(&temp, b"xx").unwrap();
        ASSET.receive(&temp, 2, &b"c"[..], |_| Ok(())).unwrap();
        assert!(ASSET.publish(&temp, &path, |_| Ok(())).is_err());
        assert!(!temp.exists());
        assert!(ASSET.receive(&temp, 0, &b"abcd"[..], |_| Ok(())).is_err());
        assert!(!temp.exists());
        assert!(
            ASSET
                .receive(&temp, 0, &b"abc"[..], |n| {
                    if n > 0 {
                        return Err(io::Error::other("cancelled"));
                    }
                    Ok(())
                })
                .is_err()
        );
        assert!(!path.exists());
    }
}
