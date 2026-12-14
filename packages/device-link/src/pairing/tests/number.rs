use super::*;

#[tokio::test]
async fn i3_i4_incomplete_comparison_ends_the_claim_before_review() {
    for tag in 0x20u8..=0x23 {
        let mut d = Node::new(Role::DialOnly, "camera").await;
        let mut a = Node::new(Role::AcceptOnly, "receiver").await;
        if tag.is_multiple_of(2) {
            d.engine.drop_message = Some(tag);
        } else {
            a.engine.drop_message = Some(tag);
        }
        let invitation = a.offer().await;
        d.join(&invitation).await;
        let (Candidate::Pair(client), Candidate::Pair(server)) =
            d.candidates(&mut a, Purpose::Pair).await
        else {
            panic!()
        };
        let (join, host) = timeout(Duration::from_secs(5), async {
            tokio::join!(d.engine.pair(client), a.engine.pair(server))
        })
        .await
        .unwrap();
        assert!(join.is_err() && host.is_err(), "lost {tag:02x}");
        for node in [&d, &a] {
            assert_eq!(node.policy.enrollment.load(SeqCst), 1);
            assert!(node.engine.attempts.review().is_err());
            assert!(node.engine.attempts.current().is_err());
            assert!(node.memory.history.lock().unwrap().is_empty());
        }
        tokio::join!(d.close(), a.close());
    }
}
