//! Protobuf, as little as needed: a message's fields read as they come
//! (MANGA Plus's, Zebrack's and Manga UP!'s APIs answer in it), without
//! knowing its schema; which field is which, each site's module says.

/// A field's value: a number, or bytes (a string, or a message inside).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

/// A message's fields in order (number, value); stops at anything that
/// doesn't read.
pub struct Fields<'a> {
    buf: &'a [u8],
    at: usize,
}

pub fn fields(buf: &[u8]) -> Fields<'_> {
    Fields { buf, at: 0 }
}

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *self.buf.get(self.at)?;
            self.at += 1;
            n |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                return Some(n);
            }
        }
        None
    }

    fn skip(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.buf.len())?;
        let out = &self.buf[self.at..end];
        self.at = end;
        Some(out)
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u64, Value<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        if self.at >= self.buf.len() {
            return None;
        }
        let key = self.varint()?;
        let value = match key & 7 {
            0 => Value::Int(self.varint()?),
            1 => Value::Bytes(self.skip(8)?),
            2 => {
                let n = usize::try_from(self.varint()?).ok()?;
                Value::Bytes(self.skip(n)?)
            }
            5 => Value::Bytes(self.skip(4)?),
            _ => {
                // (Something it doesn't send: the rest unread.)
                self.at = self.buf.len();
                return None;
            }
        };
        Some((key >> 3, value))
    }
}

/// Every message (or string) under field `n`.
pub fn all(buf: &[u8], n: u64) -> impl Iterator<Item = &[u8]> {
    fields(buf).filter_map(move |(f, v)| match v {
        Value::Bytes(b) if f == n => Some(b),
        _ => None,
    })
}

/// The first message (or string) under field `n`.
pub fn one(buf: &[u8], n: u64) -> Option<&[u8]> {
    all(buf, n).next()
}

pub fn text(buf: &[u8], n: u64) -> Option<String> {
    one(buf, n)
        .and_then(|b| std::str::from_utf8(b).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

pub fn int(buf: &[u8], n: u64) -> Option<u64> {
    fields(buf).find_map(|(f, v)| match v {
        Value::Int(i) if f == n => Some(i),
        _ => None,
    })
}
