//! Q7. Force flow control with a frame larger than the advertised window.
//! This toy codec accepts one exact frame followed by FIN per stream.
use std::{future::poll_fn, pin::Pin, sync::Mutex, task::Poll, time::Duration};

use anyhow::{Result, ensure};
use iroh::endpoint::{ReadError, ReadExactError, RecvStream, SendStream};
use tokio::time::timeout;

use crate::driver;

const RESET: u32 = 71;
const LIMIT: usize = 8192;
const SLICE: usize = 512;

#[derive(Default)]
struct Gate {
    revoked: bool,
    polls: usize,
    bytes: usize,
}

struct Writer<'a> {
    gate: &'a Mutex<Gate>,
    stream: SendStream,
    finished: bool,
}

impl<'a> Writer<'a> {
    fn new(gate: &'a Mutex<Gate>, stream: SendStream) -> Result<Self> {
        stream.set_priority(1)?;
        Ok(Self {
            gate,
            stream,
            finished: false,
        })
    }

    async fn write(&mut self, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            let slice = &data[..data.len().min(SLICE)];
            let n = poll_fn(|cx| {
                let mut gate = self.gate.lock().unwrap();
                if gate.revoked {
                    return Poll::Ready(Err(anyhow::anyhow!("revoked")));
                }
                gate.polls += 1;
                let n = std::task::ready!(Pin::new(&mut self.stream).poll_write(cx, slice))?;
                gate.bytes += n;
                Poll::Ready(Ok(n))
            })
            .await?;
            ensure!(n > 0);
            data = &data[n..];
        }
        Ok(())
    }

    fn finish(mut self) -> Result<()> {
        let gate = self.gate.lock().unwrap();
        ensure!(!gate.revoked, "revoked");
        self.stream.finish()?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for Writer<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.stream.reset(RESET.into());
        }
    }
}

#[derive(Debug, PartialEq)]
enum Received {
    Reset,
    Truncated,
    Complete,
}

async fn frame_len(rx: &mut RecvStream) -> Result<usize> {
    let mut header = [0; 2];
    rx.read_exact(&mut header).await?;
    let len = usize::from(u16::from_be_bytes(header));
    ensure!(len <= LIMIT);
    Ok(len)
}

async fn strict_body(rx: &mut RecvStream, len: usize, effects: &mut usize) -> Result<Received> {
    let mut body = vec![0; len];
    match rx.read_exact(&mut body).await {
        Err(ReadExactError::ReadError(ReadError::Reset(code))) if code == RESET.into() => {
            return Ok(Received::Reset);
        }
        Err(ReadExactError::FinishedEarly(_)) => return Ok(Received::Truncated),
        other => other?,
    }
    match rx.read(&mut [0]).await {
        Err(ReadError::Reset(code)) if code == RESET.into() => return Ok(Received::Reset),
        other => ensure!(other?.is_none()),
    }
    ensure!(body.iter().all(|&b| b == 42));
    *effects += 1;
    Ok(Received::Complete)
}

async fn blocked() -> Result<()> {
    let a = driver::local().await?;
    let b = driver::local().await?;
    let (out, incoming) = driver::connect(&a, &b).await?;
    let mut effects = 0;
    let header = (LIMIT as u16).to_be_bytes();
    let gate = Mutex::new(Gate::default());
    let (tx, _) = out.open_bi().await?;
    let mut writer = Writer::new(&gate, tx)?;
    writer.write(&header).await?;
    let (_, mut rx) = incoming.accept_bi().await?;
    let len = frame_len(&mut rx).await?;
    {
        let write = writer.write(&[42; LIMIT]);
        tokio::pin!(write);
        // Poll until the actual native stream returns Pending, without
        // letting the receiver return further credit yet.
        let first_poll = poll_fn(|cx| Poll::Ready(write.as_mut().poll(cx))).await;
        ensure!(first_poll.is_pending());
        let polls = {
            let mut state = gate.try_lock().expect("lock held across Pending");
            ensure!(state.bytes == 4096 && state.polls > state.bytes / SLICE);
            println!(
                "blocked after {} bytes, {} native polls",
                state.bytes, state.polls
            );
            state.revoked = true;
            state.polls
        };
        // Re-poll the same future. No additional native poll is allowed.
        ensure!(write.await.is_err());
        ensure!(gate.lock().unwrap().polls == polls);
    }

    // Read the entire transmitted prefix before abandoning this frame.
    let mut bytes = [0; 4094];
    rx.read_exact(&mut bytes).await?;
    ensure!(bytes == [42; 4094]);
    drop(writer);
    let remaining = len.checked_sub(bytes.len()).expect("bounded test prefix");
    let received = strict_body(&mut rx, remaining, &mut effects).await?;
    ensure!(received == Received::Reset && effects == 0);
    tokio::join!(a.close(), b.close());
    Ok(())
}

#[tokio::test]
async fn q7_i6_i11_blocked_write_is_reservable_and_resets() -> Result<()> {
    timeout(Duration::from_secs(10), blocked()).await?
}

#[tokio::test]
async fn q7_i6_i11_abandon_before_finish_and_clean_truncation() -> Result<()> {
    timeout(Duration::from_secs(10), async {
        let a = driver::local().await?;
        let b = driver::local().await?;
        let (out, incoming) = driver::connect(&a, &b).await?;
        let mut effects = 0;
        for expected in [Received::Truncated, Received::Reset, Received::Complete] {
            let gate = Mutex::new(Gate::default());
            let (tx, _) = out.open_bi().await?;
            let mut writer = Writer::new(&gate, tx)?;
            writer.write(&[0, 2, 42]).await?;
            if expected != Received::Truncated {
                writer.write(&[42]).await?;
            }
            let (_, mut rx) = incoming.accept_bi().await?;
            let len = frame_len(&mut rx).await?;
            if expected == Received::Reset {
                gate.lock().unwrap().revoked = true;
                ensure!(writer.finish().is_err());
            } else {
                writer.finish()?;
            }
            ensure!(strict_body(&mut rx, len, &mut effects).await? == expected);
            ensure!(effects == usize::from(expected == Received::Complete));
        }
        tokio::join!(a.close(), b.close());
        anyhow::Ok(())
    })
    .await?
}
