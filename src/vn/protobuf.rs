//! Protocol Buffers, as far as Steam's messages need them: a message
//! written field by field, and one read into its fields (by number; no
//! schema).

use anyhow::{Result, bail};

/// A message being written.
#[derive(Clone, Debug, Default)]
pub struct Writer(Vec<u8>);

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }

    fn key(&mut self, field: u32, wire: u8) {
        put_varint(&mut self.0, ((field as u64) << 3) | wire as u64);
    }

    /// uint32, uint64, enums.
    pub fn varint(mut self, field: u32, v: u64) -> Self {
        self.key(field, 0);
        put_varint(&mut self.0, v);
        self
    }

    /// int32 (a negative one sign-extended, as protobuf writes it).
    pub fn int32(self, field: u32, v: i32) -> Self {
        self.varint(field, v as i64 as u64)
    }

    pub fn bool(self, field: u32, v: bool) -> Self {
        self.varint(field, v as u64)
    }

    pub fn fixed64(mut self, field: u32, v: u64) -> Self {
        self.key(field, 1);
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn fixed32(mut self, field: u32, v: u32) -> Self {
        self.key(field, 5);
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn float(self, field: u32, v: f32) -> Self {
        self.fixed32(field, v.to_bits())
    }

    pub fn bytes(mut self, field: u32, v: &[u8]) -> Self {
        self.key(field, 2);
        put_varint(&mut self.0, v.len() as u64);
        self.0.extend_from_slice(v);
        self
    }

    pub fn string(self, field: u32, v: &str) -> Self {
        self.bytes(field, v.as_bytes())
    }

    pub fn message(self, field: u32, m: Writer) -> Self {
        self.bytes(field, &m.0)
    }

    pub fn finish(self) -> Vec<u8> {
        self.0
    }
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn get_varint(b: &[u8], at: &mut usize) -> Result<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let Some(&byte) = b.get(*at) else {
            bail!("a protobuf message ended inside a number");
        };
        *at += 1;
        v |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Ok(v);
        }
    }
    bail!("a protobuf number was too long")
}

/// A field's value, as it was written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

/// A message read: its fields, in order (a repeated one each time).
#[derive(Clone, Debug, Default)]
pub struct Message<'a> {
    pub fields: Vec<(u32, Value<'a>)>,
}

impl<'a> Message<'a> {
    pub fn parse(b: &'a [u8]) -> Result<Self> {
        let mut fields = Vec::new();
        let mut at = 0;
        while at < b.len() {
            let key = get_varint(b, &mut at)?;
            let field = (key >> 3) as u32;
            let value = match key & 7 {
                0 => Value::Varint(get_varint(b, &mut at)?),
                1 => {
                    let Some(v) = b.get(at..at + 8) else {
                        bail!("a protobuf message ended inside a field");
                    };
                    at += 8;
                    Value::Fixed64(u64::from_le_bytes(v.try_into().unwrap()))
                }
                2 => {
                    let len = get_varint(b, &mut at)? as usize;
                    let Some(v) = at.checked_add(len).and_then(|end| b.get(at..end)) else {
                        bail!("a protobuf message ended inside a field");
                    };
                    at += len;
                    Value::Bytes(v)
                }
                5 => {
                    let Some(v) = b.get(at..at + 4) else {
                        bail!("a protobuf message ended inside a field");
                    };
                    at += 4;
                    Value::Fixed32(u32::from_le_bytes(v.try_into().unwrap()))
                }
                w => bail!("a protobuf field of an unknown kind ({w})"),
            };
            fields.push((field, value));
        }
        Ok(Message { fields })
    }

    fn last(&self, field: u32) -> Option<Value<'a>> {
        self.fields
            .iter()
            .rev()
            .find(|(f, _)| *f == field)
            .map(|(_, v)| *v)
    }

    /// A number, however it was written.
    pub fn u64(&self, field: u32) -> Option<u64> {
        match self.last(field)? {
            Value::Varint(v) | Value::Fixed64(v) => Some(v),
            Value::Fixed32(v) => Some(v as u64),
            Value::Bytes(_) => None,
        }
    }

    pub fn u32(&self, field: u32) -> Option<u32> {
        self.u64(field).map(|v| v as u32)
    }

    pub fn i32(&self, field: u32) -> Option<i32> {
        self.u64(field).map(|v| v as i32)
    }

    pub fn bool(&self, field: u32) -> Option<bool> {
        self.u64(field).map(|v| v != 0)
    }

    pub fn float(&self, field: u32) -> Option<f32> {
        match self.last(field)? {
            Value::Fixed32(v) => Some(f32::from_bits(v)),
            _ => None,
        }
    }

    pub fn bytes(&self, field: u32) -> Option<&'a [u8]> {
        match self.last(field)? {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn string(&self, field: u32) -> Option<String> {
        self.bytes(field)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }

    /// A repeated message field's messages.
    pub fn messages(&self, field: u32) -> Vec<Message<'a>> {
        self.fields
            .iter()
            .filter(|(f, _)| *f == field)
            .filter_map(|(_, v)| match v {
                Value::Bytes(b) => Message::parse(b).ok(),
                _ => None,
            })
            .collect()
    }

    /// A repeated number field's numbers (packed or not).
    pub fn u64s(&self, field: u32) -> Vec<u64> {
        let mut out = Vec::new();
        for (_, v) in self.fields.iter().filter(|(f, _)| *f == field) {
            match v {
                Value::Varint(n) | Value::Fixed64(n) => out.push(*n),
                Value::Fixed32(n) => out.push(*n as u64),
                Value::Bytes(b) => {
                    let mut at = 0;
                    while at < b.len() {
                        match get_varint(b, &mut at) {
                            Ok(n) => out.push(n),
                            Err(_) => break,
                        }
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_fields() {
        let inner = Writer::new().varint(1, 300).string(2, "lamp");
        let b = Writer::new()
            .varint(1, 150)
            .int32(2, -2)
            .fixed64(3, 76561198000000417)
            .bytes(4, &[1, 2, 3])
            .message(5, inner.clone())
            .message(5, inner)
            .bool(6, true)
            .float(7, 1.5)
            .varint(8, 4)
            .varint(8, 5)
            .bytes(9, &[0x96, 0x01, 0x07])
            .finish();
        // (Google's own example: 150 is 08 96 01.)
        assert_eq!(&b[..3], [0x08, 0x96, 0x01]);
        let m = Message::parse(&b).unwrap();
        assert_eq!(m.u32(1), Some(150));
        assert_eq!(m.i32(2), Some(-2));
        assert_eq!(m.u64(3), Some(76561198000000417));
        assert_eq!(m.bytes(4), Some(&[1u8, 2, 3][..]));
        let inner = m.messages(5);
        assert_eq!(inner.len(), 2);
        assert_eq!(inner[0].u32(1), Some(300));
        assert_eq!(inner[1].string(2).as_deref(), Some("lamp"));
        assert_eq!(m.bool(6), Some(true));
        assert_eq!(m.float(7), Some(1.5));
        assert_eq!(m.u64s(8), [4, 5]);
        assert_eq!(m.u64s(9), [150, 7], "packed");
        assert_eq!(m.u32(99), None);
        assert!(Message::parse(&[0x0a, 0x05, 1]).is_err());
    }
}
