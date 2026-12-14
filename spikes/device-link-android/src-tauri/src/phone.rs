use super::{config, ping, vault};
use device_link::{Channel, Kind, Link, PairedNode, Phase, Review, Role};
use serde::Serialize;
use std::{sync::Arc, time::Duration};
use tauri::{State, WebviewWindow};
use tokio::{
    runtime::Handle,
    sync::{Mutex, OnceCell},
    time::timeout,
};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, &'static str>;
type Probe<'a> = State<'a, OnceCell<Phone>>;

struct Phone {
    node: PairedNode,
    stream: Arc<Mutex<Option<(Link, Channel)>>>,
    decision: Mutex<Option<Review>>,
}

async fn connect(window: WebviewWindow) -> Result<Phone> {
    let cfg = config(Role::DialOnly, vault::identity(window).await?)
        .map_err(|_| "Invalid configuration")?;
    let (node, mut incoming) = PairedNode::start(&Handle::current(), cfg)
        .await
        .map_err(|_| "Cannot start the dialer")?;
    let stream = Arc::new(Mutex::new(None));
    let active = stream.clone();
    tokio::spawn(async move {
        while let Some(link) = incoming.recv().await {
            let context = link.context();
            if let Ok(Ok(channel)) =
                timeout(Duration::from_secs(10), link.open(Kind::Control)).await
            {
                *active.lock().await = Some((link, channel));
                context.closed().await;
                active.lock().await.take();
            } else {
                context.disconnect();
            }
        }
    });
    Ok(Phone {
        node,
        stream,
        decision: Mutex::new(None),
    })
}

#[tauri::command]
async fn start(window: WebviewWindow, state: Probe<'_>) -> Result<()> {
    state.get_or_try_init(|| connect(window)).await?;
    Ok(())
}

fn phone<'a>(state: &'a Probe<'_>) -> Result<&'a Phone> {
    state.get().ok_or("Start the probe first")
}

#[tauri::command]
async fn join(state: Probe<'_>, text: String) -> Result<()> {
    let text = Zeroizing::new(text);
    let phone = phone(&state)?;
    if phone.node.status().snapshot().attempt.saved.is_some() {
        return Err("Restart the probe before pairing again");
    }
    phone
        .node
        .join(text.trim())
        .await
        .map_err(|_| "Could not join the invitation")?;
    Ok(())
}

#[derive(Serialize)]
struct Display {
    phase: String,
    number: Option<String>,
    attempt: Option<String>,
    browsing: bool,
    ready: bool,
    paired: bool,
}

fn tag(attempt: device_link::AttemptId) -> String {
    attempt
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[tauri::command]
async fn status(state: Probe<'_>) -> Result<Display> {
    let phone = phone(&state)?;
    let mut decision = phone.decision.lock().await;
    let snapshot = phone.node.status().snapshot();
    let attempt = snapshot.attempt;
    if attempt.phase != Phase::Reviewing {
        decision.take();
    } else if decision.as_ref().map(|r| r.attempt) != attempt.attempt {
        *decision = phone
            .node
            .review()
            .await
            .ok()
            .filter(|r| Some(r.attempt) == attempt.attempt);
    }
    Ok(Display {
        phase: format!("{:?}", attempt.phase),
        number: decision.as_ref().map(|r| format!("{:06}", r.number)),
        attempt: attempt.attempt.map(tag),
        browsing: snapshot.discovering,
        ready: snapshot.connected > 0 && phone.stream.lock().await.is_some(),
        paired: attempt.saved.is_some(),
    })
}

#[tauri::command]
async fn decide(state: Probe<'_>, attempt: String, approve: bool) -> Result<()> {
    let phone = phone(&state)?;
    let mut decision = phone.decision.lock().await;
    let id = phone
        .node
        .status()
        .snapshot()
        .attempt
        .attempt
        .filter(|&id| tag(id) == attempt)
        .ok_or("Attempt ended")?;
    if approve {
        let review = decision
            .take_if(|r| r.attempt == id)
            .ok_or("Review expired")?;
        phone
            .node
            .approve(review)
            .await
            .map_err(|_| "Approval failed")?;
    } else {
        decision.take();
        phone
            .node
            .cancel(id)
            .await
            .map_err(|_| "Could not cancel")?;
    }
    Ok(())
}

#[tauri::command]
async fn exchange(state: Probe<'_>, sequence: u32) -> Result<()> {
    let phone = phone(&state)?;
    let mut slot = phone.stream.lock().await;
    let (link, channel) = slot.as_mut().ok_or("Waiting for a connection")?;
    if !matches!(
        timeout(Duration::from_secs(5), ping(channel, sequence.into())).await,
        Ok(Ok(()))
    ) {
        link.context().disconnect();
        slot.take();
        return Err("Echo failed. Waiting for reconnect");
    }
    Ok(())
}

#[tauri::command]
fn wake(state: Probe<'_>) -> Result<()> {
    phone(&state)?.node.wake();
    Ok(())
}

#[tauri::mobile_entry_point]
pub fn run() {
    tauri::Builder::default()
        .manage(OnceCell::<Phone>::new())
        .invoke_handler(tauri::generate_handler![
            start, join, status, decide, exchange, wake
        ])
        .run(tauri::generate_context!())
        .expect("probe runtime failed");
}
