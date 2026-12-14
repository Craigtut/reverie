use device_link::{Error, Identity, PairedNode, Phase, Role};
use link_probe::{config, echo, review};
use std::io::{self, IsTerminal, Write};
use tokio::runtime::Handle;

struct Prompt;
impl Prompt {
    fn open() -> Self {
        print!("\x1b[?1049h\x1b[H");
        Self
    }
}

impl Drop for Prompt {
    fn drop(&mut self) {
        print!("\x1b[?1049l");
        let _ = io::stdout().flush();
    }
}

async fn session(host: &PairedNode, mut incoming: device_link::LinkReceiver) -> Result<(), Error> {
    let mut status = host.status();
    let invite = host.host().await?;
    {
        let _screen = Prompt::open();
        println!("Paste this invitation on the probe phone.");
        invite.display(|value| println!("{value}"))?;
        while status.snapshot().attempt.phase == Phase::Open {
            status.changed().await?;
        }
    }
    let candidate = review(host).await?;
    let approved = {
        let _screen = Prompt::open();
        println!("{} can send echo counters only.", candidate.enrollment.name);
        println!(
            "Compare {:06} on both devices. Type yes only if they match.",
            candidate.number
        );
        io::stdout().flush().map_err(|_| Error::Offline)?;
        let (send, receive) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = send.send(io::stdin().read_line(&mut line).is_ok() && line.trim() == "yes");
        });
        tokio::select! {
            result = receive => result.unwrap_or(false),
            _ = async {
                while status.snapshot().attempt.phase == Phase::Reviewing {
                    if status.changed().await.is_err() { break; }
                }
            } => return Err(Error::Cancelled),
        }
    };
    if !approved {
        host.decline(candidate).await?;
        return Ok(());
    }
    host.approve(candidate).await?;
    println!("Waiting for the probe. Press Ctrl+C to end this disposable session.");
    while let Some(link) = incoming.recv().await {
        println!(
            "Connected. Local discovery active = {}",
            host.status().snapshot().discovering
        );
        let _ = echo(&link).await;
        link.context().disconnect();
        println!("Disconnected. Waiting for reconnect.");
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("Use an interactive terminal. Do not log the invitation.");
        return Err(Error::Policy);
    }
    let cfg = config(Role::AcceptOnly, Identity::disposable()?)?;
    let (host, incoming) = PairedNode::start(&Handle::current(), cfg).await?;
    let result = tokio::select! {
        biased;
        _ = tokio::signal::ctrl_c() => Ok(()),
        result = session(&host, incoming) => result,
    };
    host.shutdown().await?;
    result
}
