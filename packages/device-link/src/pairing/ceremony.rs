//! A single ordered exchange owns a claim. The two approval decisions and
//! the entire durable sequence must belong to its original connection.
use std::{sync::Arc, time::Duration};

use super::{
    Engine,
    attempt::{Attempt, Guard, Phase},
    exchange::Control,
    trust::{Binding, Record, State, Trust},
};
use crate::{
    PairingId, PeerId, Role,
    driver::{
        Error, Result,
        policy::{Direction, Purpose},
        session::{Negotiation, Pair},
    },
    wire::{
        self,
        profile::Enrollment,
        transcript::{Comparison, Save, verify},
    },
};

struct Claimed {
    guard: Guard,
    peer: PeerId,
    profile: Enrollment,
    binding: Binding,
    digest: [u8; 32],
}

struct SaveSequence<'a> {
    trust: &'a Trust,
    claim: &'a Claimed,
    pairing: PairingId,
}

impl Engine {
    #[cfg(test)]
    pub(crate) async fn pair(&self, session: Negotiation<Pair>) -> Result<PairingId> {
        self.pair_for(session, self.attempts.current()?).await
    }

    pub(super) async fn pair_for(
        &self,
        mut session: Negotiation<Pair>,
        attempt: Arc<Attempt>,
    ) -> Result<PairingId> {
        attempt.check()?;
        let joining = session.direction == Direction::Dial;
        if (joining && attempt.host != session.peer) || (!joining && attempt.host != self.local) {
            return Err(Error::Policy);
        }
        let lost = session.cancellation();
        let mut owns = joining;
        let ready = {
            let exchange = async {
                let mut control = Control::begin(
                    &mut session,
                    self.local,
                    &self.protocols,
                    Purpose::Pair,
                    attempt.id.0,
                )
                .await?;
                #[cfg(test)]
                {
                    control.drop_message = self.drop_message;
                }

                attempt.check()?;
                let claim = self
                    .enroll(&session, &mut control, &attempt, &mut owns)
                    .await?;
                self.approve(&claim, &mut control).await?;
                Ok((claim, control))
            };
            tokio::pin!(exchange);
            loop {
                tokio::select! {
                    biased;
                    result=&mut exchange=>break result,
                    _=attempt.stop.cancelled()=>break Err(Error::Cancelled),
                    _=lost.cancelled()=>break Err(Error::Offline),
                    _=tokio::time::sleep(Duration::from_millis(200))=>{
                        if let Err(e)=attempt.check(){break Err(e);}
                    }
                }
            }
        };
        // Once a save has started we must observe its actual outcome. A
        // cancelled waiter cannot discard the result of a durable write.
        let result = match ready {
            Ok((claim, mut control)) => self.save(&claim, &mut control).await,
            Err(error) => Err(error),
        };
        match result {
            Ok(id) => attempt.end(Phase::Done, Some(id)),
            Err(_) if owns => attempt.end(Phase::Failed, None),
            _ => {}
        }
        result
    }

    async fn enroll(
        &self,
        session: &Negotiation<Pair>,
        control: &mut Control,
        attempt: &Arc<Attempt>,
        owns: &mut bool,
    ) -> Result<Claimed> {
        let local = self.profile.encode()?;
        if self.profile.role != self.protocols.role {
            return Err(Error::Policy);
        }
        let peer = session.peer;
        let (guard, bytes, enrollment) = match control.direction {
            Direction::Dial => {
                let proof = attempt.join_proof(&control.tx, &local)?;
                control.send(&proof).await?;
                let msg = control.stream.reader.read(357).await?;
                let remote = profile_body(msg.bytes(), 6)?;
                let enrollment = control.tx.enrollment_digest(&local, remote);
                verify(msg.bytes(), &control.tx.host(remote, &enrollment))?;
                let guard = attempt.claim(&control.tx, None, session.cancellation())?;
                (guard, remote.to_vec(), enrollment)
            }
            Direction::Accept => {
                let msg = control.stream.reader.read(357).await?;
                let remote = profile_body(msg.bytes(), 5)?;
                let guard = attempt.claim(
                    &control.tx,
                    Some((msg.bytes(), remote)),
                    session.cancellation(),
                )?;
                let enrollment = control.tx.enrollment_digest(remote, &local);
                (guard, remote.to_vec(), enrollment)
            }
        };
        *owns = true;
        let profile = Enrollment::decode(&bytes)?;
        if matches!(
            (control.direction, profile.role),
            (Direction::Dial, Role::DialOnly | Role::Viewer)
                | (Direction::Accept, Role::AcceptOnly)
        ) {
            return Err(Error::Policy);
        }
        session.review_until(attempt.until).await?;
        attempt.check()?;
        let binding = self.validate(peer, &profile).await?;
        attempt.check()?;
        if control.direction == Direction::Accept {
            control.send(&control.tx.host(&local, &enrollment)).await?;
        }
        let digest = Self::compare(control, attempt, enrollment).await?;
        Ok(Claimed {
            guard,
            peer,
            profile,
            binding,
            digest,
        })
    }

    async fn compare(
        control: &mut Control,
        attempt: &Attempt,
        enrollment: [u8; 32],
    ) -> Result<[u8; 32]> {
        let local = Comparison::new(enrollment, control.direction)?;
        let commitment = local.commitment();
        match control.direction {
            Direction::Dial => {
                attempt.check()?;
                control.send(&commitment).await?;
                let bound = local.bind(control.stream.reader.read(33).await?.bytes())?;
                attempt.check()?;
                control.send(&bound.opening()).await?;
                bound.finish(control.stream.reader.read(33).await?.bytes())
            }
            Direction::Accept => {
                let bound = local.bind(control.stream.reader.read(33).await?.bytes())?;
                attempt.check()?;
                control.send(&commitment).await?;
                let opening = bound.opening();
                let digest = bound.finish(control.stream.reader.read(33).await?.bytes())?;
                attempt.check()?;
                control.send(&opening).await?;
                Ok(digest)
            }
        }
    }

    async fn approve(&self, claim: &Claimed, control: &mut Control) -> Result<()> {
        let tx = &control.tx;
        let t = &claim.digest;
        claim
            .guard
            .confirm(
                claim.peer,
                claim.profile.clone(),
                claim.binding.clone(),
                *t,
                tx.number(t)?,
            )
            .await?;
        control
            .exchange(
                &tx.approve(Direction::Dial, t),
                &tx.approve(Direction::Accept, t),
            )
            .await?;
        claim.guard.begin_save()
    }

    async fn save(&self, claim: &Claimed, control: &mut Control) -> Result<PairingId> {
        let t = &claim.digest;
        let pairing = match control.direction {
            Direction::Accept => PairingId(*wire::random()?),
            Direction::Dial => {
                let first = claim.guard.network(control.stream.reader.read(81)).await?;
                let message = first.bytes();
                if message.len() != 81 {
                    return Err(Error::Malformed);
                }
                let id = PairingId(message[1..17].try_into().unwrap());
                verify(message, &control.tx.save(Save::Pending, id, t))?;
                id
            }
        };
        let saves = SaveSequence {
            trust: &self.trust,
            claim,
            pairing,
        };
        let record = Record {
            attempt: claim.guard.attempt.id,
            peer_confirmed: false,
            local: self.local,
            peer: claim.peer,
            pairing,
            digest: *t,
            role: claim.profile.role,
            binding: claim.binding.clone(),
            state: State::Pending,
            deadline: Some(claim.guard.expires()),
        };
        self.trust.pending(record, &claim.guard).await?;
        let result = match control.direction {
            Direction::Accept => saves.host(control).await,
            Direction::Dial => saves.join(control).await,
        };
        if result.is_err() {
            self.trust.retire(pairing).await?;
        }
        result.map(|()| pairing)
    }
}

fn profile_body(message: &[u8], tag: u8) -> Result<&[u8]> {
    if message.len() < 34 || message[0] != tag {
        return Err(Error::Malformed);
    }
    Ok(&message[1..message.len() - 32])
}

impl SaveSequence<'_> {
    async fn host(&self, c: &mut Control) -> Result<()> {
        let g = self.pairing;
        let t = &self.claim.digest;
        let guard = &self.claim.guard;
        guard.saving()?;
        guard
            .network(c.send(&c.tx.save(Save::Pending, g, t)))
            .await?;
        guard
            .network(c.expect(&c.tx.save(Save::Stored, g, t)))
            .await?;
        self.trust
            .advance(g, State::Pending, State::Committed, guard)
            .await?;
        guard.saving()?;
        guard
            .network(c.send(&c.tx.save(Save::Commit, g, t)))
            .await?;
        guard
            .network(c.expect(&c.tx.save(Save::Receipt, g, t)))
            .await?;
        self.trust
            .advance(g, State::Committed, State::Active, guard)
            .await?;
        // A lost notification cannot reverse a durable activation.
        if guard.notifying().is_ok() {
            let saved = c.tx.save(Save::Saved, g, t);
            #[cfg(test)]
            let saved = {
                let mut bytes = saved;
                if c.drop_message == Some(0x8c) {
                    bytes[1] ^= 1;
                }
                bytes
            };
            if guard.network(c.send(&saved)).await.is_ok() {
                guard.drain_notification().await;
            }
        }
        Ok(())
    }

    async fn join(&self, c: &mut Control) -> Result<()> {
        let g = self.pairing;
        let t = &self.claim.digest;
        let guard = &self.claim.guard;
        guard.saving()?;
        guard
            .network(c.send(&c.tx.save(Save::Stored, g, t)))
            .await?;
        guard
            .network(c.expect(&c.tx.save(Save::Commit, g, t)))
            .await?;
        self.trust
            .advance(g, State::Pending, State::Active, guard)
            .await?;
        if guard.notifying().is_ok()
            && guard
                .network(c.send(&c.tx.save(Save::Receipt, g, t)))
                .await
                .is_ok()
            && guard.notifying().is_ok()
            && guard
                .network(c.expect(&c.tx.save(Save::Saved, g, t)))
                .await
                .is_ok()
        {
            // Only this original exchange may record confirmation. Losing
            // evidence leaves the durable grant visible for removal.
            let _ = self.trust.confirm(g, guard).await;
        }
        Ok(())
    }
}
