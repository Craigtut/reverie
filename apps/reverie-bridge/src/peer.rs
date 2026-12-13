//! Fixed SSH command. Only the first 16 bytes belong to the relay.
use reverie_core::peer_endpoint;
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    process::ExitCode,
    thread,
};
use uuid::Uuid;

fn main() -> ExitCode {
    if std::env::args_os().nth(1).is_some() || relay().is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn relay() -> io::Result<()> {
    let mut locator = [0; 16];
    io::stdin().read_exact(&mut locator)?;
    let mut owner = peer_endpoint::connect(Uuid::from_bytes(locator))?;
    let mut upload = owner.try_clone()?;
    // SSH EOF cancels the owner read. If the owner closes first, main exits
    // without waiting for a blocked stdin read in this single-use process.
    thread::Builder::new().spawn(move || {
        let _ = forward(io::stdin().lock(), &mut upload);
        let _ = upload.shutdown(Shutdown::Both);
    })?;
    forward(&mut owner, io::stdout().lock())
}

fn forward(mut from: impl Read, mut to: impl Write) -> io::Result<()> {
    let mut buffer = [0; 16 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => {
                to.write_all(&buffer[..count])?;
                to.flush()?;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}
