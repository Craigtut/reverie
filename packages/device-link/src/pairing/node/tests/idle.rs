use super::*;

fn idle(s: Snapshot) -> bool {
    s.trust.active == 0 && s.connected == 0 && !s.listening && !s.discovering
}

async fn check_empty_start(device: &Device) {
    #[cfg(feature = "discovery")]
    let discovery = Discovery::Local;
    #[cfg(not(feature = "discovery"))]
    let discovery = Discovery::Off;
    let reads = device.store.loads.load(SeqCst);
    let (node, _links) = device.launch(Network::Direct, discovery).await;
    let initial = node.status().snapshot();
    let refresh = initial.route_refresh;
    assert!(idle(initial));
    node.wake();
    wait(&node, |s| s.route_refresh != refresh).await;
    assert!(idle(node.status().snapshot()));
    node.network_changed().await.unwrap();
    assert!(idle(node.status().snapshot()));
    node.shutdown().await.unwrap();
    assert_eq!(device.store.loads.load(SeqCst), reads);
}

#[tokio::test]
async fn i7_i14_empty_devices_stay_idle_across_wake_network_change_and_restart() {
    let desktop = Device::new("studio", Role::Both);
    let viewer = Device::new("pocket", Role::Viewer);
    check_empty_start(&desktop).await;
    check_empty_start(&viewer).await;

    let (a, mut left) = viewer.launch(Network::Loopback, Discovery::Off).await;
    let (b, mut right) = desktop.launch(Network::Loopback, Discovery::Off).await;
    approve(&a, &b).await;
    let (x, _y) = connected(&mut left, &mut right).await;
    let id = x.context().pairing();
    for node in [&a, &b] {
        let removal = node.remove(id).await.unwrap();
        assert_eq!(removal.durable, Outcome::Committed);
        removal.cleanup.unwrap();
        wait(node, idle).await;
        node.shutdown().await.unwrap();
    }
    check_empty_start(&desktop).await;
    check_empty_start(&viewer).await;
}

#[tokio::test]
async fn i14_cancelling_the_only_invitation_releases_its_udp_port() {
    let (host, _links) = Device::new("studio", Role::Both)
        .launch(Network::Loopback, Discovery::Off)
        .await;
    let offer = host.host().await.unwrap();
    let address = offer
        .display(|text| {
            crate::wire::invite::Invitation::import(
                text,
                &offer.protocols,
                Network::Loopback,
                Identity::disposable().unwrap().peer,
                crate::pairing::attempt::now().unwrap(),
            )
        })
        .unwrap()
        .unwrap()
        .routes[0];
    assert!(address.ip().is_loopback());
    assert_eq!(
        std::net::UdpSocket::bind(address).unwrap_err().kind(),
        std::io::ErrorKind::AddrInUse
    );
    host.cancel(offer.attempt).await.unwrap();
    wait(&host, idle).await;
    let _released = std::net::UdpSocket::bind(address).unwrap();
    host.shutdown().await.unwrap();
}
