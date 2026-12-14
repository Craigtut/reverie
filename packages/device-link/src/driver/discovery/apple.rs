//! The application declares the channel-specific types in Info.plist.
//! Run the native browser on the same owned thread as stock discovery.
use super::*;
use std::collections::BTreeMap;

pub(super) fn browse(
    name: String,
    network: Network,
    mut interests: watch::Receiver<Interests>,
    output: mpsc::Sender<Sighting>,
    ready: oneshot::Sender<()>,
) {
    let kind = format!("_{name}._udp");
    let mut ready = Some(ready);
    loop {
        let peers = interests.borrow_and_update().peers.clone();
        let keys = peers.iter().map(|p| *p.as_bytes()).collect::<Vec<_>>();
        let Ok(mut browser) = device_link_bonjour::Browser::new(&kind, &keys) else {
            return;
        };
        if let Some(signal) = ready.take()
            && signal.send(()).is_err()
        {
            return;
        }
        let mut previous = BTreeMap::new();
        loop {
            match interests.has_changed() {
                Err(_) => return,
                Ok(true) if interests.borrow_and_update().peers != peers => break,
                _ => {}
            }
            let Ok(updates) = browser.poll() else { return };
            for (key, addresses) in updates {
                let peer = PeerId(key);
                let routes = addresses
                    .into_iter()
                    .filter_map(|a| network.route(a).ok())
                    .collect::<Vec<_>>();
                if previous.get(&peer) == Some(&routes) {
                    continue;
                }
                if output
                    .try_send(Sighting {
                        peer,
                        routes: routes.clone(),
                    })
                    .is_ok()
                {
                    previous.insert(peer, routes);
                }
            }
        }
    }
}
