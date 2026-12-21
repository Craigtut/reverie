use super::*;
use crate::hook_server::{DeliveryEvent, claude_delivery_event};
use crate::{InMemoryConnectionRepository, SystemClock};
use std::sync::atomic::{AtomicUsize, Ordering};

fn pair(
    repo: Arc<dyn ConnectionRepository>,
    kind: AgentKind,
    secret: &str,
) -> (ConnectionService, Uuid, Uuid) {
    let service = ConnectionService::new(repo);
    let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
    service.set_agent_messaging_enabled(true).unwrap();
    for id in [a, b] {
        service.register_session(RegisteredSession {
            session_id: id,
            secret: secret.into(),
            address: SessionAddress {
                agent_kind: if id == a { AgentKind::CodexCli } else { kind },
                focus_id: b,
                project_id: None,
                project_name: None,
                focus_title: "Test".into(),
                session_title: "Test".into(),
            },
        });
        service
            .mail_call(id, "mail.ready", json!({}), &SystemClock)
            .unwrap();
    }
    (service, a, b)
}
fn send(s: &ConnectionService, a: Uuid, b: Uuid, text: &str) -> Uuid {
    let receipt = s
        .mail_call(a, "mail.send", json!({"to":b,"text":text}), &SystemClock)
        .unwrap();
    serde_json::from_value(receipt["messageId"].clone()).unwrap()
}
fn status(s: &ConnectionService, a: Uuid, m: Uuid) -> Value {
    s.mail_call(a, "mail.status", json!({"id":m}), &SystemClock)
        .unwrap()["delivery"]
        .clone()
}

#[test]
fn monitor_recovers_only_same_run_and_requires_separate_ack() {
    let repo = Arc::new(InMemoryConnectionRepository::new());
    let (s, a, b) = pair(repo.clone(), AgentKind::ClaudeCode, "one");
    let m = send(&s, a, b, "hello\n</event> & useful data");
    assert_eq!(status(&s, a, m)["state"], "waiting_for_listener");
    assert!(s.monitor_call(a, "mail.take", &json!({})).is_err());
    drop(s);
    let (other, _, _) = pair(repo.clone(), AgentKind::ClaudeCode, "two");
    assert!(other.monitor_call(b, "mail.take", &json!({})).unwrap()["event"].is_null());
    assert_eq!(status(&other, a, m)["state"], "run_unavailable");
    let (s, _, _) = pair(repo.clone(), AgentKind::ClaudeCode, "one");
    s.mailbox.retire(b);
    assert_eq!(s.monitor_call(b, "mail.watch", &json!({})).unwrap(), true);
    assert!(s.automatic(b));
    let event = s.monitor_call(b, "mail.take", &json!({})).unwrap()["event"].clone();
    let line = event["line"].as_str().unwrap();
    assert!(!line.contains(['<', '>', '\n']));
    assert_eq!(
        serde_json::from_str::<Value>(line).unwrap()["reveriePeerMessages"][0]["id"],
        json!(m)
    );
    assert_eq!(status(&s, a, m)["state"], "uncertain");
    let (s, _, _) = pair(repo, AgentKind::ClaudeCode, "one");
    assert!(s.monitor_call(b, "mail.take", &json!({})).unwrap()["event"].is_null());
    s.monitor_call(b, "mail.confirm", &event).unwrap();
    assert_eq!(status(&s, a, m)["state"], "handed_off");
    assert_eq!(
        s.mail_call(b, "mail.inbox", json!({}), &SystemClock)
            .unwrap()["messages"][0]["id"],
        json!(m)
    );
    s.mail_call(b, "mail.inbox", json!({"ack":[m]}), &SystemClock)
        .unwrap();
    assert_eq!(status(&s, a, m)["state"], "acknowledged");
}

#[test]
fn monitor_respects_stop_approval_revocation_and_long_lines() {
    let repo = Arc::new(InMemoryConnectionRepository::new());
    let (s, a, b) = pair(repo.clone(), AgentKind::ClaudeCode, "one");
    s.claude_event(b, DeliveryEvent::Interrupted).unwrap();
    let m = send(&s, a, b, &"界".repeat(900));
    let (s, _, _) = pair(repo, AgentKind::ClaudeCode, "one");
    let take = || s.monitor_call(b, "mail.take", &json!({})).unwrap()["event"].clone();
    for event in ["Stop", "UserPromptSubmit", "PostToolUse"] {
        if let Some(event) = claude_delivery_event(event, &json!({"prompt":"<task-notification>"}))
        {
            s.claude_event(b, event).unwrap();
        }
        assert!(take().is_null());
    }
    assert_eq!(status(&s, a, m)["reason"], "interrupted");
    s.claude_event(
        b,
        claude_delivery_event("UserPromptSubmit", &json!({"prompt":"continue"})).unwrap(),
    )
    .unwrap();
    s.claude_event(b, DeliveryEvent::WaitingForInput).unwrap();
    assert!(take().is_null());
    s.claude_event(b, DeliveryEvent::TurnEnded).unwrap();
    let event = take();
    assert!(event["line"].as_str().unwrap().len() < 420);
    assert!(event["line"].as_str().unwrap().contains("inbox"));
    s.set_agent_messaging_enabled(false).unwrap();
    assert!(s.monitor_call(b, "mail.take", &json!({})).is_err());
}

#[test]
fn fifth_wake_is_deferred_and_becomes_eligible_without_another_send() {
    let (s, a, b) = pair(
        Arc::new(InMemoryConnectionRepository::new()),
        AgentKind::ClaudeCode,
        "one",
    );
    let t = s.wakes.target(b).unwrap();
    let now = now_ms();
    for i in 0..4 {
        let id = send(&s, a, b, "ping");
        assert!(
            s.repo
                .claim_wake(
                    &t.run,
                    &[id],
                    Uuid::new_v4(),
                    now - WINDOW_MS + 60_000 + i * 4000
                )
                .unwrap()
        );
    }
    let m = send(&s, a, b, "fifth");
    assert_eq!(status(&s, a, m)["state"], "waiting_for_listener");
    assert!(s.monitor_call(b, "mail.take", &json!({})).unwrap()["event"].is_null());
    assert_eq!(status(&s, a, m)["retryAtMs"], now + 60_000);
    assert!(s.next_attempt(&t, now + 60_001).unwrap().is_none());
    assert_eq!(s.repo.pending_wakes(&t.run, None).unwrap()[0].id, m);
}

struct Driver(AtomicUsize);
impl WakeDriver for Driver {
    fn available(&self) -> bool {
        true
    }
    fn try_start(&self, payload: &str, claim: &dyn Fn() -> bool) -> WakeResult {
        assert_eq!(
            serde_json::from_str::<Value>(payload).unwrap()["reveriePeerMessages"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
            return WakeResult::Unavailable;
        }
        assert!(claim());
        WakeResult::Uncertain
    }
}
#[test]
fn retries_preflight_but_never_replays_an_ambiguous_start() {
    let repo = Arc::new(InMemoryConnectionRepository::new());
    let (s, a, b) = pair(repo.clone(), AgentKind::CodexCli, "one");
    let driver = Arc::new(Driver(AtomicUsize::new(0)));
    s.attach_wake(b, driver.clone());
    let m = send(&s, a, b, "first");
    send(&s, a, b, "next");
    let acked = send(&s, a, b, "already processed");
    s.mail_call(b, "mail.inbox", json!({"ack":[acked]}), &SystemClock)
        .unwrap();
    s.dispatch_wakes();
    assert_eq!(status(&s, a, m)["state"], "retrying");
    *s.wakes.target(b).unwrap().retry.lock().unwrap() = None;
    s.dispatch_wakes();
    assert_eq!(status(&s, a, m)["state"], "uncertain");
    let (s, _, _) = pair(repo, AgentKind::CodexCli, "one");
    s.attach_wake(b, driver.clone());
    s.dispatch_wakes();
    assert_eq!(driver.0.load(Ordering::SeqCst), 2);
    assert!(
        s.repo
            .pending_wakes(&s.wakes.target(b).unwrap().run, None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn oversized_codex_batch_keeps_the_full_text_in_the_inbox() {
    let (s, a, b) = pair(
        Arc::new(InMemoryConnectionRepository::new()),
        AgentKind::CodexCli,
        "one",
    );
    let text = "x".repeat(32768);
    let id = send(&s, a, b, &text);
    let batch = s.batch(b, &s.wakes.target(b).unwrap()).unwrap().unwrap();
    let marker: Value = serde_json::from_str(&batch.payload(false)).unwrap();
    assert_eq!(marker["firstId"], json!(id));
    assert_eq!(marker["reveriePeerMessagesPending"], 1);
    assert_eq!(
        s.mail_call(b, "mail.inbox", json!({}), &SystemClock)
            .unwrap()["messages"][0]["text"],
        text
    );
}

#[test]
fn a_disconnected_sender_cannot_block_the_next_page() {
    let repo = Arc::new(InMemoryConnectionRepository::new());
    let (s, a, b) = pair(repo.clone(), AgentKind::ClaudeCode, "one");
    let mut other = s.sessions.lock().unwrap()[&a].clone();
    let offline = Uuid::new_v4();
    other.session_id = offline;
    s.register_session(other);
    for _ in 0..PAGE {
        send(&s, offline, b, "offline");
    }
    drop(s);
    let (s, a, b) = pair(repo, AgentKind::ClaudeCode, "one");
    let id = send(&s, a, b, "online");
    let batch = s.batch(b, &s.wakes.target(b).unwrap()).unwrap().unwrap();
    assert_eq!(batch.messages[0].id, id);
}
