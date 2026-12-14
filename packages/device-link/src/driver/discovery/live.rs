//! Exercise the stock publisher and its subscriber with two real addresses
//! from each disposable endpoint. No changes to the machine's interfaces.
use super::*;
use crate::driver::{
    disposable_source,
    policy::{Pairing, Registration},
    supervisor::Driver,
};
use tokio::runtime::Handle;

const APP: &str = "link-discovery-test";

struct Publisher {
    driver: Driver,
    browser: Browser,
    peer: PeerId,
    subscriber: PeerId,
    lan: SocketAddr,
    overlay: SocketAddr,
}

impl Publisher {
    async fn start(channel: Channel, subscriber: PeerId) -> Self {
        let protocols = Protocols::new(APP, channel, Role::AcceptOnly).unwrap();
        let (peer, source) = disposable_source();
        let (driver, _incoming) = Driver::start(
            &Handle::current(),
            source,
            peer,
            protocols.clone(),
            Network::Direct,
        );
        driver
            .configure(Registration::new(Pairing::Closed, [(subscriber, Role::DialOnly)]).unwrap())
            .await
            .unwrap();
        let (lan, overlay) = timeout(Duration::from_secs(8), async {
            loop {
                if let Some(binding) = driver.binding() {
                    let mut lan = None;
                    let mut overlay = None;
                    for addr in binding.routes {
                        if let SocketAddr::V4(v4) = addr {
                            if v4.ip().is_private() {
                                lan = Some(addr);
                            } else if matches!(v4.ip().octets(), [100, 64..=127, _, _]) {
                                overlay = Some(addr);
                            }
                        }
                    }
                    if let (Some(lan), Some(overlay)) = (lan, overlay) {
                        return (lan, overlay);
                    }
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("requires a private LAN and overlay IPv4 address");
        let browser = Browser::start(
            peer,
            &protocols,
            Network::Direct,
            Interests {
                peers: vec![subscriber],
                routes: vec![lan, overlay],
            },
        )
        .await
        .unwrap();
        Self {
            driver,
            browser,
            peer,
            subscriber,
            lan,
            overlay,
        }
    }

    fn publish(&self, routes: &[SocketAddr]) {
        self.browser.update(Interests {
            peers: vec![self.subscriber],
            routes: routes.to_vec(),
        });
    }

    async fn stop(mut self) {
        self.browser.shutdown().await.unwrap();
        self.driver.shutdown().await.unwrap();
    }
}

async fn observe(channel: Channel, local: PeerId, peers: &[PeerId]) -> Browser {
    // Both IDs pass the interest filter. Only the service name separates
    // the channels, so an event from the other publisher fails the test.
    Browser::start(
        local,
        &Protocols::new(APP, channel, Role::DialOnly).unwrap(),
        Network::Direct,
        Interests {
            peers: peers.to_vec(),
            routes: Vec::new(),
        },
    )
    .await
    .unwrap()
}

async fn expect(browser: &mut Browser, publisher: &Publisher, routes: &[SocketAddr]) {
    let expected = routes.iter().copied().collect::<BTreeSet<_>>();
    timeout(Duration::from_secs(18), async {
        loop {
            let event = browser.next().await.expect("subscriber stopped");
            assert!(event.peer == publisher.peer, "cross-channel event");
            if event.routes.len() == expected.len()
                && event.routes.into_iter().collect::<BTreeSet<_>>() == expected
            {
                return;
            }
        }
    })
    .await
    .expect("advertised address set was not observed");
}

#[tokio::test]
#[ignore = "requires multicast, LAN and overlay IPv4 on the same machine"]
async fn i5_i12_live_address_withdrawal_and_channel_isolation() {
    let dev = Publisher::start(Channel::Development, disposable_source().0).await;
    let prod = Publisher::start(Channel::Production, disposable_source().0).await;
    let both = [dev.peer, prod.peer];
    let mut a = observe(Channel::Development, dev.subscriber, &both).await;
    let mut b = observe(Channel::Production, prod.subscriber, &both).await;
    let dev_routes = [dev.lan, dev.overlay];
    let prod_routes = [prod.lan, prod.overlay];
    tokio::join!(
        expect(&mut a, &dev, &dev_routes),
        expect(&mut b, &prod, &prod_routes)
    );
    dev.publish(&dev_routes[..1]);
    prod.publish(&prod_routes[1..]);
    tokio::join!(
        expect(&mut a, &dev, &dev_routes[..1]),
        expect(&mut b, &prod, &prod_routes[1..])
    );
    dev.publish(&dev_routes);
    prod.publish(&prod_routes);
    tokio::join!(
        expect(&mut a, &dev, &dev_routes),
        expect(&mut b, &prod, &prod_routes)
    );
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
    dev.stop().await;
    prod.stop().await;
}

#[cfg(target_vendor = "apple")]
#[tokio::test]
#[ignore = "uses native Bonjour and a disposable stock publisher on the LAN"]
async fn i5_native_bonjour_observes_a_known_desktop() {
    let viewer = disposable_source().0;
    let publisher = Publisher::start(Channel::Development, viewer).await;
    let mut browser = Browser::start(
        viewer,
        &Protocols::new(APP, Channel::Development, Role::Viewer).unwrap(),
        Network::Direct,
        Interests {
            peers: vec![publisher.peer],
            routes: vec![],
        },
    )
    .await
    .unwrap();
    let result = timeout(Duration::from_secs(20), async {
        loop {
            let event = browser.next().await.expect("native browser stopped");
            assert!(event.peer == publisher.peer);
            if event.routes.contains(&publisher.lan) {
                return;
            }
        }
    })
    .await;
    browser.shutdown().await.unwrap();
    publisher.stop().await;
    result.expect("Bonjour did not resolve the desktop LAN address");
}
