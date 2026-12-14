use crate::{
    PeerId,
    driver::{
        Error, Result,
        frame::{Frame, Stream},
        policy::{Direction, Protocols, Purpose},
        session::Negotiation,
    },
    wire::{
        self,
        transcript::{self, Transcript, verify},
    },
};

pub(super) struct Control {
    #[cfg(test)]
    pub(super) drop_message: Option<u8>,
    pub(super) stream: Stream,
    pub(super) tx: Transcript,
    pub(super) direction: Direction,
}

impl Control {
    pub(super) async fn begin<P>(
        negotiation: &mut Negotiation<P>,
        local: PeerId,
        protocols: &Protocols,
        purpose: Purpose,
        id: [u8; 16],
    ) -> Result<Self> {
        let direction = negotiation.direction;
        let mut stream = negotiation.control().await?;
        let challenge = wire::random::<32>()?;
        let greeting = |tag| wire::concat(&[&[tag], &id, &*challenge]);
        let parse = |frame: Frame, tag: u8| -> Result<[u8; 32]> {
            let bytes = frame.bytes();
            if bytes.len() != 49 || bytes[0] != tag || bytes[1..17] != id {
                return Err(Error::Authentication);
            }
            Ok(bytes[17..].try_into().unwrap())
        };
        let alpn = protocols.alpn(purpose);
        let c = match direction {
            Direction::Dial => {
                stream
                    .writer
                    .write(&greeting(1))
                    .await
                    .map_err(|_| Error::Offline)?;
                let remote = parse(stream.reader.read(49).await?, 2)?;
                transcript::context(alpn, local, negotiation.peer, &id, &challenge, &remote)
            }
            Direction::Accept => {
                let remote = parse(stream.reader.read(49).await?, 1)?;
                stream
                    .writer
                    .write(&greeting(2))
                    .await
                    .map_err(|_| Error::Offline)?;
                transcript::context(alpn, negotiation.peer, local, &id, &remote, &challenge)
            }
        };
        let label = match purpose {
            Purpose::Pair => b"EXPORTER-device-link/1/pair",
            Purpose::Link => b"EXPORTER-device-link/1/link",
        };
        let tx = Transcript::new(c, negotiation.export(label, c).await?);
        let mut result = Self {
            #[cfg(test)]
            drop_message: None,
            stream,
            tx,
            direction,
        };
        result
            .exchange(
                &result.tx.fresh(Direction::Dial),
                &result.tx.fresh(Direction::Accept),
            )
            .await?;
        Ok(result)
    }

    pub(super) async fn send(&mut self, message: &[u8]) -> Result<()> {
        #[cfg(test)]
        if self.drop_message == Some(message[0]) {
            return Err(Error::Offline);
        }
        self.stream
            .writer
            .write(message)
            .await
            .map_err(|_| Error::Offline)
    }

    pub(super) async fn expect(&mut self, message: &[u8]) -> Result<()> {
        let frame = self.stream.reader.read(message.len()).await?;
        verify(frame.bytes(), message)
    }

    pub(super) async fn exchange(&mut self, dial: &[u8], accept: &[u8]) -> Result<()> {
        match self.direction {
            Direction::Dial => {
                self.send(dial).await?;
                self.expect(accept).await
            }
            Direction::Accept => {
                self.expect(dial).await?;
                self.send(accept).await
            }
        }
    }
}
