use super::{invite::Invitation, profile::*, transcript::*, *};
use crate::{
    AttemptId, PairingId, PeerId, Role,
    driver::policy::{Channel, Direction::*, Network, Protocols, Purpose},
};

const SPEC: &str = include_str!("../../../../docs/technical/runtime/device-links-wire.md");

#[test]
fn i4_number_rejects_the_partial_bucket_and_stops_after_sixteen_blocks() {
    assert_eq!(Transcript::reduce_number(|_| 4_293_999_999), Ok(999_999));
    assert_eq!(
        Transcript::reduce_number(|i| [4_294_000_000, 1_000_007][i as usize]),
        Ok(7)
    );
    assert_eq!(
        Transcript::reduce_number(|i| if i == 15 { 0 } else { u32::MAX }),
        Ok(0)
    );
    let mut calls = 0;
    assert_eq!(
        Transcript::reduce_number(|i| {
            assert_eq!(calls, i);
            calls += 1;
            u32::MAX
        }),
        Err(Error::Authentication)
    );
    assert_eq!(calls, 16);
}

fn vector(section: &str, label: &str) -> Vec<u8> {
    let prefix = format!("{label} = ");
    let hex = SPEC
        .split_once(section)
        .unwrap()
        .1
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap();
    assert!(hex.len().is_multiple_of(2));
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn fixture<const N: usize>(key: &str) -> [u8; N] {
    vector("## Test vectors", key).try_into().unwrap()
}

fn protocols() -> Protocols {
    Protocols::new("example", Channel::Development, Role::Both).unwrap()
}

fn compare(section: &str, label: &str, actual: &[u8]) {
    let mut expected = vector(section, label);
    assert!(verify(actual, &expected).is_ok(), "wire fixture {label}");
    for i in 0..expected.len() {
        expected[i] ^= 1;
        assert!(verify(actual, &expected).is_err());
        expected[i] ^= 1;
    }
    expected.push(0);
    assert!(verify(actual, &expected).is_err());
}

#[test]
fn i1_i2_i4_i10_transcripts_match_the_standalone_vectors() {
    let g = PairingId(fixture("G"));
    for purpose in [Purpose::Pair, Purpose::Link] {
        let protocols = protocols();
        let alpn = protocols.alpn(purpose);
        let section = std::str::from_utf8(alpn).unwrap();
        let pair = purpose == Purpose::Pair;
        let id = if pair { fixture("attempt") } else { g.0 };
        let c = context(
            alpn,
            PeerId(fixture("Kd")),
            PeerId(fixture("Ka")),
            &id,
            &fixture("d"),
            &fixture("a"),
        );
        compare(section, "C", &c);
        let e = Zeroizing::new(vector(section, "E").try_into().unwrap());
        let tx = Transcript::new(c, e);
        compare(section, "connection", &tx.connection.0);
        compare(section, "03", &tx.fresh(Dial));
        compare(section, "04", &tx.fresh(Accept));
        if pair {
            let join = Enrollment {
                role: Role::DialOnly,
                name: "Camera".into(),
                data: vec![0, 1],
            };
            let host = Enrollment {
                role: Role::AcceptOnly,
                name: "Receiver".into(),
                data: vec![2],
            };
            let (d, a) = (join.encode().unwrap(), host.encode().unwrap());
            assert!(Enrollment::decode(&d).unwrap() == join);
            assert!(Enrollment::decode(&a).unwrap() == host);
            let u = tx.enrollment_digest(&d, &a);
            compare(section, "U", &u);
            compare(section, "05", &tx.proof(&fixture("secret"), &d));
            compare(section, "06", &tx.host(&a, &u));
            let dial = Comparison::fixture(u, Dial, fixture("Nd"));
            let accept = Comparison::fixture(u, Accept, fixture("Na"));
            let qd = dial.commitment();
            let qa = accept.commitment();
            compare(section, "20", &qd);
            compare(section, "21", &qa);
            let dial = dial.bind(&qa).unwrap();
            let accept = accept.bind(&qd).unwrap();
            let nd = dial.opening();
            let na = accept.opening();
            compare(section, "22", &nd);
            compare(section, "23", &na);
            let t = accept.finish(&nd).unwrap();
            assert_eq!(dial.finish(&na).unwrap(), t);
            compare(section, "T", &t);
            compare(section, "number_block(0)", &*tx.number_block(&t, 0));
            let displayed = format!("number = {:06}", tx.number(&t).unwrap());
            assert!(SPEC.lines().any(|line| line == displayed));
            compare(section, "07/d", &tx.approve(Dial, &t));
            compare(section, "07/a", &tx.approve(Accept, &t));
            for step in [
                Save::Pending,
                Save::Stored,
                Save::Commit,
                Save::Receipt,
                Save::Saved,
            ] {
                compare(
                    section,
                    &format!("{:02x}", step as u8),
                    &tx.save(step, g, &t),
                );
            }
        } else {
            let digest = tx.link_digest(b"cam", b"rx");
            compare(section, "L", &digest);
            compare(section, "11/d", &tx.accept(Dial, &digest));
            compare(section, "11/a", &tx.accept(Accept, &digest));
            let recipient = vector(section, "12/d");
            let addresses = ["192.168.1.2:54682", "[fd00::2]:54682"].map(|a| a.parse().unwrap());
            compare(
                section,
                "14/a",
                &routes::report(
                    recipient[1..].try_into().unwrap(),
                    tx.connection,
                    &addresses,
                    Network::Direct,
                )
                .unwrap(),
            );
            let value = vector(section, "12/a");
            compare(
                section,
                "13/d",
                &opener(value[1..].try_into().unwrap(), tx.connection, 1, Dial),
            );
        }
    }
}

#[test]
fn i3_i9_i12_invitation_is_canonical_scoped_and_expiring() {
    use base64ct::{Base64UrlUnpadded, Encoding};
    let local = PeerId(fixture("Kd"));
    let net = Network::Direct;
    let ns = protocols();
    let mut invitation = Invitation {
        host: PeerId(fixture("Ka")),
        attempt: AttemptId(fixture("attempt")),
        secret: Zeroizing::new(fixture("secret")),
        expires: 1_800_000_000,
        routes: vec!["192.168.1.2:54682".parse().unwrap()],
    };
    let now = invitation.expires - 120;
    let import = |bytes: &[u8]| {
        Invitation::import(
            &Base64UrlUnpadded::encode_string(bytes),
            &ns,
            net,
            local,
            now,
        )
    };
    let mut raw = invitation.encode(&ns, net).unwrap();
    compare("example/dev/2/pair", "invitation", &raw);
    raw[2] = 1;
    assert!(matches!(import(&raw), Err(Error::Protocol)));
    raw[2] = 2;
    let text = invitation.display(&ns, net).unwrap();
    let restored = import(&raw).unwrap();
    assert_eq!(restored.routes, invitation.routes);
    assert!(restored.attempt == invitation.attempt);
    assert!(verify(&*restored.secret, &*invitation.secret).is_ok());
    for i in 0..raw.len() {
        assert!(import(&raw[..i]).is_err());
    }
    assert!(Invitation::import(&text, &ns, net, local, now - 1).is_err());
    assert!(Invitation::import(&text, &ns, net, local, now + 120).is_err());
    assert!(Invitation::import(&text, &ns, net, invitation.host, now).is_err());
    let prod = Protocols::new("example", Channel::Production, Role::Both).unwrap();
    assert!(Invitation::import(&text, &prod, net, local, now).is_err());
    assert!(import(&[0; 513]).is_err());
    raw.push(0);
    assert!(import(&raw).is_err());
    raw.pop();
    let n = raw.len();
    raw[n - 6] = 127;
    assert!(import(&raw).is_err());
    invitation
        .routes
        .push("[::ffff:192.168.1.2]:54682".parse().unwrap());
    assert!(invitation.encode(&ns, net).is_err());
    invitation.routes = vec!["[::1]:54682".parse().unwrap()];
    assert!(invitation.encode(&ns, net).is_err());
    invitation.routes = (1..=8)
        .map(|n| format!("[fd00::{n}]:9").parse().unwrap())
        .collect();
    assert_eq!(
        import(&invitation.encode(&ns, net).unwrap())
            .unwrap()
            .routes
            .len(),
        8
    );
    invitation.routes.push("10.0.0.1:9".parse().unwrap());
    assert!(invitation.encode(&ns, net).is_err());
}

#[test]
fn i9_names_enrollments_and_prefaces_reject_truncation_and_trailing_bytes() {
    let mut profile = Enrollment {
        role: Role::Both,
        name: "é".repeat(32),
        data: vec![1; 256],
    };
    let mut encoded = profile.encode().unwrap();
    assert_eq!(encoded.len(), 324);
    let mut hello = preface(&profile.data).unwrap();
    assert_eq!(parse_preface(&hello).unwrap().len(), 256);
    for i in 0..encoded.len() {
        assert!(Enrollment::decode(&encoded[..i]).is_err());
    }
    for i in 0..hello.len() {
        assert!(parse_preface(&hello[..i]).is_err());
    }
    encoded.push(0);
    hello.push(0);
    assert!(Enrollment::decode(&encoded).is_err());
    assert!(parse_preface(&hello).is_err());
    profile.data.push(0);
    assert!(profile.encode().is_err());
    assert!(preface(&profile.data).is_err());
    profile.data.clear();
    for name in ["", "x\n", "a\u{0080}", &"a".repeat(65)] {
        profile.name = name.into();
        assert!(profile.encode().is_err());
    }
}

#[test]
fn i3_comparison_checks_each_opening_direction_and_enrollment() {
    let d = vector("## Test vectors", "Bd");
    let a = vector("## Test vectors", "Ba");
    let tx = Transcript::new(fixture("C"), Zeroizing::new(fixture("E")));
    let u = tx.enrollment_digest(&d, &a);
    for (role, commit, open) in [(Dial, "21", "23"), (Accept, "20", "22")] {
        let q = vector("## Test vectors", commit);
        let n = vector("## Test vectors", open);
        let local = || Comparison::new(u, role).unwrap();
        assert!(local().bind(&n).is_err());
        assert!(local().bind(&q).unwrap().finish(&q).is_err());
        for i in 0..q.len() {
            let mut changed = q.clone();
            changed[i] ^= 1;
            assert!(local().bind(&changed).and_then(|c| c.finish(&n)).is_err());
            let mut changed = n.clone();
            changed[i] ^= 1;
            assert!(local().bind(&q).unwrap().finish(&changed).is_err());
            assert!(local().bind(&q[..i]).is_err());
            assert!(local().bind(&q).unwrap().finish(&n[..i]).is_err());
        }
        let mut changed_d = d.clone();
        changed_d[2] ^= 1;
        let mut changed_a = a.clone();
        *changed_a.last_mut().unwrap() ^= 1;
        for changed in [
            tx.enrollment_digest(&changed_d, &a),
            tx.enrollment_digest(&d, &changed_a),
            tx.enrollment_digest(&a, &d),
            Transcript::new([1; 32], Zeroizing::new(fixture("E"))).enrollment_digest(&d, &a),
        ] {
            assert!(
                Comparison::new(changed, role)
                    .unwrap()
                    .bind(&q)
                    .unwrap()
                    .finish(&n)
                    .is_err()
            );
        }
        assert!(local().bind(&[q.as_slice(), &[0]].concat()).is_err());
        assert!(
            local()
                .bind(&q)
                .unwrap()
                .finish(&[n.as_slice(), &[0]].concat())
                .is_err()
        );
    }
}

#[test]
fn i3_an_invitation_copy_and_a_different_invitation_bind_separate_reviews() {
    // Synthetic inputs only. Hold challenge, exporter and enrollment bytes fixed
    // to isolate the effect of the authenticated keys and invitation ID.
    let enrollment = |d, a, id| {
        let c = context(
            protocols().alpn(Purpose::Pair),
            PeerId(d),
            PeerId(a),
            &id,
            &fixture("d"),
            &fixture("a"),
        );
        Transcript::new(c, Zeroizing::new(fixture("E"))).enrollment_digest(
            &vector("## Test vectors", "Bd"),
            &vector("## Test vectors", "Ba"),
        )
    };
    let original = enrollment(fixture("Kd"), fixture("Ka"), fixture("attempt"));
    let copied = enrollment([3; 32], fixture("Ka"), fixture("attempt"));
    let other = enrollment(fixture("Kd"), [4; 32], [5; 16]);
    for (left, right) in [(original, copied), (original, other), (copied, other)] {
        let d = Comparison::fixture(left, Dial, fixture("Nd"));
        let a = Comparison::fixture(right, Accept, fixture("Na"));
        let (qd, qa) = (d.commitment(), a.commitment());
        let d = d.bind(&qa).unwrap();
        let a = a.bind(&qd).unwrap();
        let (nd, na) = (d.opening(), a.opening());
        assert!(a.finish(&nd).is_err());
        assert!(d.finish(&na).is_err());
    }
}

#[test]
fn i1_i5_i9_reports_are_bounded_distinct_and_bound_to_the_admitted_connection() {
    let value = [7; 32];
    let id = crate::ConnectionId([8; 16]);
    let direct = Network::Direct;
    let a = "192.168.0.1:54682".parse().unwrap();
    let b = "[fd00::1]:54682".parse().unwrap();
    let encoded = routes::report(&value, id, &[a, b], direct).unwrap();
    let read = |bytes: &[u8]| routes::parse(bytes, &value, id, direct);
    assert_eq!(read(&encoded).unwrap(), [a, b]);
    for end in 0..encoded.len() {
        assert!(read(&encoded[..end]).is_err());
    }
    for offset in 0..49 {
        let mut changed = encoded.clone();
        changed[offset] ^= 1;
        assert!(read(&changed).is_err());
    }
    let mut extra = encoded.clone();
    extra.push(0);
    assert!(read(&extra).is_err());
    assert!(routes::report(&value, id, &[a, a], direct).is_err());
    assert!(routes::report(&value, id, &[a; 17], direct).is_err());
    assert!(routes::report(&value, id, &["127.0.0.1:1234".parse().unwrap()], direct).is_err());
    let all: Vec<_> = (1..=16)
        .map(|port| std::net::SocketAddr::new(b.ip(), port))
        .collect();
    let full = routes::report(&value, id, &all, direct).unwrap();
    assert_eq!(full.len(), routes::FRAME);
    assert_eq!(read(&full).unwrap(), all);
    assert!(
        read(&routes::report(&value, id, &[], direct).unwrap())
            .unwrap()
            .is_empty()
    );
}
