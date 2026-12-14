use super::super::Engine;
use super::Discovery;
use crate::{
    Network, PeerId,
    driver::{Result, supervisor::Binding},
};
use std::net::SocketAddr;

#[cfg(feature = "discovery")]
pub(super) use enabled::DiscoveryTask;

#[cfg(feature = "discovery")]
mod enabled {
    use super::*;
    use crate::driver::discovery::{Browser, Interests};
    use tokio::time::{Duration, Instant};

    pub(in crate::pairing::node) struct DiscoveryTask {
        policy: Discovery,
        network: Network,
        browser: Option<Browser>,
        generation: Option<u64>,
        retry: Option<Instant>,
    }

    #[cfg(test)]
    #[tokio::test(start_paused = true)]
    async fn i9_closed_browser_preserves_backoff_until_network_change() {
        let mut task = DiscoveryTask::new(Discovery::Local, Network::Direct);
        task.generation = Some(42);
        task.failed().await.unwrap();
        assert_eq!(task.generation, Some(42));
        assert!(
            task.retry
                .is_some_and(|when| when >= Instant::now() + Duration::from_secs(60))
        );
        task.reset().await.unwrap();
        assert!(task.retry.is_none());
    }

    impl DiscoveryTask {
        pub(crate) async fn failed(&mut self) -> Result<()> {
            // Preserve the binding generation. Otherwise sync treats the
            // next tick as a new network and clears this retry deadline.
            if let Some(browser) = self.browser.take() {
                browser.shutdown().await?;
            }
            self.retry = Some(Instant::now() + Duration::from_secs(60));
            Ok(())
        }

        pub(crate) fn new(policy: Discovery, network: Network) -> Self {
            Self {
                policy,
                network,
                browser: None,
                generation: None,
                retry: None,
            }
        }

        pub(crate) fn active(&self) -> bool {
            self.browser.is_some()
        }

        pub(crate) async fn reset(&mut self) -> Result<()> {
            self.retry = None;
            self.generation = None;
            if let Some(browser) = self.browser.take() {
                browser.shutdown().await?;
            }
            Ok(())
        }

        pub(crate) async fn sync(
            &mut self,
            engine: &Engine,
            binding: Option<Binding>,
        ) -> Result<()> {
            let Some(binding) = binding.filter(|_| self.policy != Discovery::Off) else {
                return self.reset().await;
            };
            let interests = Interests {
                peers: engine
                    .trust
                    .pins()
                    .into_iter()
                    .map(|(peer, _)| peer)
                    .collect(),
                routes: binding.routes,
            };
            if interests.peers.is_empty() {
                return self.reset().await;
            }
            if self.generation != Some(binding.generation)
                || self.browser.as_ref().is_some_and(Browser::expired)
            {
                self.reset().await?;
                self.generation = Some(binding.generation);
            }
            if let Some(browser) = &self.browser {
                browser.update(interests);
                return Ok(());
            }
            if self.retry.is_some_and(|retry| retry > Instant::now()) {
                return Ok(());
            }
            self.retry = Some(Instant::now() + Duration::from_secs(60));
            #[cfg(test)]
            if self.policy == Discovery::Blocked {
                return Ok(());
            }
            match Browser::start(engine.local, &engine.protocols, self.network, interests).await {
                Ok(browser) => self.browser = Some(browser),
                Err(crate::Error::Offline) => (),
                Err(error) => return Err(error),
            }
            Ok(())
        }

        pub(crate) async fn next(&mut self) -> Option<(PeerId, Vec<SocketAddr>)> {
            if let Some(browser) = &mut self.browser {
                return browser.next().await.map(|s| (s.peer, s.routes));
            }
            std::future::pending().await
        }
    }
}

#[cfg(not(feature = "discovery"))]
pub(super) struct DiscoveryTask;

#[cfg(not(feature = "discovery"))]
impl DiscoveryTask {
    pub(super) async fn failed(&mut self) -> Result<()> {
        Ok(())
    }
    pub(super) fn new(_: Discovery, _: Network) -> Self {
        Self
    }
    pub(super) fn active(&self) -> bool {
        false
    }
    pub(super) async fn reset(&mut self) -> Result<()> {
        Ok(())
    }
    pub(super) async fn sync(&mut self, _: &Engine, _: Option<Binding>) -> Result<()> {
        Ok(())
    }
    pub(super) async fn next(&mut self) -> Option<(PeerId, Vec<SocketAddr>)> {
        std::future::pending().await
    }
}
