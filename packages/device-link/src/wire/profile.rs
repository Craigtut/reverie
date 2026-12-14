use super::{Bytes, Decoder, concat};
use crate::{
    Role,
    driver::{Error, Result},
};

const NAME: usize = 64;
const DATA: usize = 256;

#[derive(Clone, PartialEq, Eq)]
pub struct Enrollment {
    pub role: Role,
    pub name: String,
    pub data: Vec<u8>,
}

impl Enrollment {
    pub(crate) fn encode(&self) -> Result<Bytes> {
        if self.name.is_empty()
            || self.name.len() > NAME
            || self.name.chars().any(char::is_control)
            || self.data.len() > DATA
        {
            return Err(Error::Policy);
        }
        let role = match self.role {
            Role::Both => 0,
            Role::DialOnly => 1,
            Role::AcceptOnly => 2,
            Role::Viewer => 3,
        };
        Ok(concat(&[
            &[role, self.name.len() as u8],
            self.name.as_bytes(),
            &(self.data.len() as u16).to_be_bytes(),
            &self.data,
        ]))
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        let mut input = Decoder(bytes);
        let role = match input.byte()? {
            0 => Role::Both,
            1 => Role::DialOnly,
            2 => Role::AcceptOnly,
            3 => Role::Viewer,
            _ => return Err(Error::Protocol),
        };
        let name = std::str::from_utf8(input.short(NAME)?).map_err(|_| Error::Malformed)?;
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err(Error::Policy);
        }
        let data = input.long(DATA)?;
        input.end()?;
        Ok(Self {
            role,
            name: name.to_owned(),
            data: data.to_vec(),
        })
    }
}

pub(crate) fn preface(value: &[u8]) -> Result<Bytes> {
    if value.len() > DATA {
        return Err(Error::Limit);
    }
    Ok(concat(&[
        &[0x10],
        &(value.len() as u16).to_be_bytes(),
        value,
    ]))
}

pub(crate) fn parse_preface(bytes: &[u8]) -> Result<&[u8]> {
    let mut input = Decoder(bytes);
    if input.byte()? != 0x10 {
        return Err(Error::Protocol);
    }
    let value = input.long(DATA)?;
    input.end()?;
    Ok(value)
}
