use crate::{
    Action, Command, MAX_PROMPT_BYTES, Receipt, Workspace,
    agents::{Event, Exchange},
};
use serde::{
    Deserialize, Serialize,
    de::{self, DeserializeOwned, IgnoredAny, SeqAccess, Visitor},
};
use std::{
    fmt,
    io::{self, Write},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", deny_unknown_fields)]
pub enum Request {
    Command {
        request: Command,
    },
    GetOperation {
        owner: Uuid,
        connection: Uuid,
        operation_id: Uuid,
    },
}

const MAX_ROWS: usize = 50_000;
pub const PROJECTION_BYTES: usize = 8 * 1024 * 1024;
pub const CONTROL_BYTES: usize = 128 * 1024;
pub const AGENT_BYTES: usize = 2 * 1024 * 1024;
pub const DIRECTORY_ROWS: usize = 1024;
pub const MESSAGE_BYTES: usize = 32 * 1024;

#[derive(Debug, Copy, Clone)]
pub struct Invalid;

// Refuse growth before copying a chunk. Never include serde's error text,
// which can contain input or unknown field names, in a protocol error.
struct Buffer(Vec<u8>, usize);
impl Write for Buffer {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if b.len() > self.1 - self.0.len() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.0.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn encode(data: &impl Serialize, max: usize) -> Result<Vec<u8>, Invalid> {
    let mut output = Buffer(Vec::new(), max);
    serde_json::to_writer(&mut output, data).map_err(|_| Invalid)?;
    Ok(output.0)
}

pub(super) fn decode<T: DeserializeOwned>(bytes: &[u8], max: usize) -> Result<T, Invalid> {
    if bytes.is_empty() || bytes.len() > max {
        return Err(Invalid);
    }
    serde_json::from_slice(bytes).map_err(|_| Invalid)
}

// Count without constructing any rows or reserving a Vec. Budget the sum
// across the eight projection arrays before deserializing a single row.
struct Rows<const LIMIT: usize>(usize);
impl<'de, const LIMIT: usize> Deserialize<'de> for Rows<LIMIT> {
    fn deserialize<D: de::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        struct Count<const N: usize>;
        impl<'de, const N: usize> Visitor<'de> for Count<N> {
            type Value = Rows<N>;
            fn expecting(&self, fmt: &mut fmt::Formatter) -> fmt::Result {
                fmt.write_str("bounded rows")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut len = 0;
                while seq.next_element::<IgnoredAny>()?.is_some() {
                    if len == N {
                        return Err(de::Error::custom("row limit"));
                    }
                    len += 1;
                }
                Ok(Rows(len))
            }
        }
        de.deserialize_seq(Count::<LIMIT>)
    }
}
#[derive(Deserialize)]
struct Layout {
    projects: Rows<MAX_ROWS>,
    topics: Rows<MAX_ROWS>,
    sessions: Rows<MAX_ROWS>,
    control: Offers,
}
#[derive(Deserialize)]
struct Offers {
    targets: Rows<MAX_ROWS>,
    runs: Rows<MAX_ROWS>,
    resumes: Rows<MAX_ROWS>,
    approvals: Rows<MAX_ROWS>,
    unavailable: Rows<MAX_ROWS>,
}

fn check_rows(bytes: &[u8]) -> Result<(), Invalid> {
    let shape: Layout = decode(bytes, PROJECTION_BYTES)?;
    let c = shape.control;
    if shape.projects.0
        + shape.topics.0
        + shape.sessions.0
        + c.targets.0
        + c.runs.0
        + c.resumes.0
        + c.approvals.0
        + c.unavailable.0
        > MAX_ROWS
    {
        return Err(Invalid);
    }
    Ok(())
}

pub fn projection(view: &Workspace) -> Result<Vec<u8>, Invalid> {
    let bytes = encode(view, PROJECTION_BYTES)?;
    check_rows(&bytes)?;
    Ok(bytes)
}
pub fn read_projection(bytes: &[u8], owner: Uuid, connection: Uuid) -> Result<Workspace, Invalid> {
    check_rows(bytes)?;
    let view: Workspace = decode(bytes, PROJECTION_BYTES)?;
    if view.machine_id != owner
        || view
            .control
            .as_ref()
            .is_none_or(|c| c.connection != connection)
    {
        return Err(Invalid);
    }
    Ok(view)
}
// Commands and agent events have a single largest text field. Check every
// JSON string against its stream's ceiling before serde can grow its escape
// scratch buffer or materialize a tagged enum. Serde checks the grammar.
fn check_text(bytes: &[u8], packet: usize, limit: usize) -> Result<(), Invalid> {
    if bytes.len() > packet {
        return Err(Invalid);
    }
    let mut iter = bytes.iter().copied();
    while let Some(byte) = iter.next() {
        if byte != b'"' {
            continue;
        }
        let mut size = 0;
        loop {
            match iter.next().ok_or(Invalid)? {
                b'"' => break,
                b'\\' if iter.next().ok_or(Invalid)? == b'u' => {
                    let mut unit = 0u16;
                    for _ in 0..4 {
                        let digit = char::from(iter.next().ok_or(Invalid)?)
                            .to_digit(16)
                            .ok_or(Invalid)?;
                        unit = (unit << 4) | digit as u16;
                    }
                    // Each half of a valid surrogate pair contributes two
                    // bytes to its four-byte UTF-8 scalar.
                    size += match unit {
                        0..=0x7f => 1,
                        0x80..=0x7ff | 0xd800..=0xdfff => 2,
                        _ => 3,
                    };
                }
                _ => size += 1,
            }
            if size > limit {
                return Err(Invalid);
            }
        }
    }
    Ok(())
}

pub fn command(request: &Request) -> Result<Vec<u8>, Invalid> {
    encode(request, CONTROL_BYTES)
}
pub fn read_command(
    bytes: &[u8],
    owner: Uuid,
    connection: Uuid,
) -> Result<(Uuid, Option<Action>), Invalid> {
    check_text(bytes, CONTROL_BYTES, MAX_PROMPT_BYTES)?;
    match decode(bytes, CONTROL_BYTES)? {
        Request::Command { request }
            if request.owner == owner
                && request.connection == connection
                && !request.operation_id.is_nil() =>
        {
            if let Action::Create { prompt, .. } = &request.action
                && (prompt.len() > MAX_PROMPT_BYTES || prompt.contains('\0'))
            {
                return Err(Invalid);
            }
            Ok((request.operation_id, Some(request.action)))
        }
        Request::GetOperation {
            owner: id,
            connection: link,
            operation_id,
        } if id == owner && link == connection && !operation_id.is_nil() => {
            Ok((operation_id, None))
        }
        _ => Err(Invalid),
    }
}
pub fn receipt(value: &Receipt) -> Result<Vec<u8>, Invalid> {
    encode(value, CONTROL_BYTES)
}
pub fn read_receipt(bytes: &[u8]) -> Result<Receipt, Invalid> {
    decode(bytes, CONTROL_BYTES)
}
fn agent_limits(msg: &Exchange) -> Result<(), Invalid> {
    if msg
        .directory
        .as_ref()
        .is_some_and(|d| d.len() > DIRECTORY_ROWS)
    {
        return Err(Invalid);
    }
    if let Some((
        _,
        Event::Submit { body, .. }
        | Event::Message { body, .. }
        | Event::Invite { reason: body, .. },
    )) = &msg.next
        && body.len() > MESSAGE_BYTES
    {
        return Err(Invalid);
    }
    Ok(())
}
pub fn agents(msg: &Exchange) -> Result<Vec<u8>, Invalid> {
    agent_limits(msg)?;
    encode(msg, AGENT_BYTES)
}
pub fn read_agents(bytes: &[u8]) -> Result<Exchange, Invalid> {
    #[derive(Deserialize)]
    struct Shape {
        #[serde(rename = "directory")]
        _rows: Option<Rows<DIRECTORY_ROWS>>,
    }
    check_text(bytes, AGENT_BYTES, MESSAGE_BYTES)?;
    let _: Shape = decode(bytes, AGENT_BYTES)?;
    let msg = decode(bytes, AGENT_BYTES)?;
    agent_limits(&msg)?;
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_rejects_polling_and_lookups_for_another_link() {
        let owner = Uuid::new_v4();
        let connection = Uuid::new_v4();
        let operation_id = Uuid::new_v4();
        let packet = command(&Request::GetOperation {
            owner,
            connection,
            operation_id,
        })
        .unwrap();
        let (id, action) = read_command(&packet, owner, connection).unwrap();
        assert_eq!(id, operation_id);
        assert!(action.is_none());
        assert!(read_command(&packet, Uuid::new_v4(), connection).is_err());
        assert!(read_command(&packet, owner, Uuid::new_v4()).is_err());
        assert!(read_command(br#"{"op":"Observe"}"#, owner, connection).is_err());
    }

    #[test]
    fn i9_projection_checks_all_rows_before_decoding_and_rejects_extra_fields() {
        let empty = |rows: &str| {
            format!(
                r#"{{"projects":[{rows}],"topics":[null],"sessions":[],"control":{{"targets":[],"runs":[],"resumes":[],"approvals":[],"unavailable":[]}}}}"#
            )
        };
        let mut rows = "0,".repeat(MAX_ROWS - 2);
        rows.push('0');
        assert!(check_rows(empty(&rows).as_bytes()).is_ok());
        rows.push_str(",0");
        assert!(check_rows(empty(&rows).as_bytes()).is_err());
        let mut doc =
            serde_json::json!({"machineId":Uuid::new_v4(),"projects":[],"topics":[],"sessions":[]});
        assert!(serde_json::from_value::<Workspace>(doc.clone()).is_ok());
        doc["extra"] = true.into();
        assert!(serde_json::from_value::<Workspace>(doc).is_err());
        assert!(
            decode::<Rows<DIRECTORY_ROWS>>(
                format!("[{}0]", "0,".repeat(1024)).as_bytes(),
                AGENT_BYTES
            )
            .is_err()
        );
        assert!(encode(&"abcd", 5).is_err());
        assert_eq!(encode(&"abcd", 6).unwrap().len(), 6);
    }

    #[test]
    fn escaped_strings_are_budgeted_in_decoded_utf8_bytes() {
        let owner = Uuid::new_v4();
        let connection = Uuid::new_v4();
        for extra in ["", "x"] {
            let prompt = format!("{}{}", "a".repeat(MAX_PROMPT_BYTES), extra);
            let req = Request::Command {
                request: crate::Command {
                    owner,
                    connection,
                    operation_id: Uuid::new_v4(),
                    action: Action::Create {
                        project_id: None,
                        topic_id: Uuid::new_v4(),
                        agent: "test".into(),
                        policy_revision: "1".into(),
                        launch_policy_override: None,
                        prompt: prompt.clone(),
                    },
                },
            };
            let encoded = serde_json::to_string(&req).unwrap().replace(
                &prompt,
                &format!("{}{}", r"\u0061".repeat(MAX_PROMPT_BYTES), extra),
            );
            assert_eq!(
                read_command(encoded.as_bytes(), owner, connection).is_ok(),
                extra.is_empty()
            );
            let body = format!("{}{}", "a".repeat(MESSAGE_BYTES), extra);
            let msg = Exchange {
                epoch: owner,
                receiver: None,
                directory: None,
                received: 0,
                reply_stored: false,
                next: Some((
                    1,
                    Event::Message {
                        channel: connection,
                        body: body.clone(),
                    },
                )),
            };
            let encoded = serde_json::to_string(&msg).unwrap().replace(
                &body,
                &format!("{}{}", r"\ud83d\ude00".repeat(MESSAGE_BYTES / 4), extra),
            );
            assert_eq!(read_agents(encoded.as_bytes()).is_ok(), extra.is_empty());
        }
    }
}
