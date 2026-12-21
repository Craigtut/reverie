//! A watch only signals readiness. A fresh authenticated take reserves mail,
//! so a dead or superseded long poll can never consume a delivery.
use super::*;
use crate::bridge_protocol::{MonitorBatch, MonitorEvent};
use crate::hook_server::DeliveryEvent;
use anyhow::Context;

impl ConnectionService {
    pub(crate) fn monitor_call(
        &self,
        id: SessionId,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        self.require_active(id)?;
        let target = self
            .wakes
            .target(id)
            .filter(|t| t.kind == AgentKind::ClaudeCode)
            .context("Expected Claude session")?;
        let t = &*target;
        *t.monitor_seen.lock().unwrap() = Some(Instant::now());
        match method {
            "mail.watch" => {
                let version = self.mailbox.version();
                if self.batch(id, t)?.is_some() {
                    return Ok(json!(true));
                }
                let timeout = match self.next_attempt(t, now_ms())? {
                    Some(ms) => Duration::from_millis((ms - now_ms()).clamp(100, 15000) as u64),
                    None => Duration::from_secs(15),
                };
                self.mailbox.wait_for_change(version, timeout);
                Ok(json!(false))
            }
            "mail.take" => {
                let _guard = t.dispatch.lock().unwrap();
                let event = if let Some(batch) = self.batch(id, t)?
                    && self.claim(id, t, &batch)?
                {
                    Some(MonitorEvent {
                        attempt: batch.attempt,
                        line: batch.payload(true),
                    })
                } else {
                    None
                };
                Ok(json!(MonitorBatch { event }))
            }
            "mail.confirm" => {
                self.repo
                    .confirm_wake(&t.run, serde_json::from_value(params["attempt"].clone())?)?;
                Ok(json!(true))
            }
            _ => bail!("Unknown monitor operation"),
        }
    }

    pub(crate) fn claude_event(&self, id: SessionId, event: DeliveryEvent) -> Result<()> {
        let Some(t) = self
            .wakes
            .target(id)
            .filter(|t| t.kind == AgentKind::ClaudeCode)
        else {
            return Ok(());
        };
        let next = match event {
            DeliveryEvent::Interrupted => Some(Pause::Interrupted),
            DeliveryEvent::WaitingForInput => Some(Pause::Approval),
            DeliveryEvent::TurnEnded | DeliveryEvent::Prompt => None,
        };
        let previous = self.repo.wake_pause(&t.run)?;
        if previous == next
            || (previous == Some(Pause::Interrupted) && event != DeliveryEvent::Prompt)
        {
            return Ok(());
        }
        self.repo.set_wake_pause(&t.run, next)?;
        self.mailbox.changed();
        Ok(())
    }
}
