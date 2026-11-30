//! Valve's KeyValues: Steam's apps' details are written in its text form
//! ("appinfo" { "common" { … } }), its packages' (what a license has)
//! in its binary one.

use anyhow::{Result, bail};

/// A key's value: text, or keys of its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kv {
    pub value: Option<String>,
    pub children: Vec<(String, Kv)>,
}

impl Kv {
    fn text_of(v: impl Into<String>) -> Kv {
        Kv {
            value: Some(v.into()),
            children: Vec::new(),
        }
    }

    /// A key under this one (its name as any case).
    pub fn get(&self, key: &str) -> Option<&Kv> {
        self.children
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }

    /// A key some keys down.
    pub fn at(&self, keys: &[&str]) -> Option<&Kv> {
        keys.iter().try_fold(self, |kv, k| kv.get(k))
    }

    /// A key's text under this one.
    pub fn str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(|v| v.value.as_deref())
    }

    /// The text of a key some keys down.
    pub fn str_at(&self, keys: &[&str]) -> Option<&str> {
        self.at(keys).and_then(|v| v.value.as_deref())
    }

    /// A key's number under this one.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn num(&self, key: &str) -> Option<u64> {
        self.str(key).and_then(|s| s.trim().parse().ok())
    }

    /// The text values of the keys under this one ("0" "1207" "1" "1300").
    pub fn values(&self) -> impl Iterator<Item = &str> {
        self.children.iter().filter_map(|(_, v)| v.value.as_deref())
    }
}

/// The text form.
pub fn parse_text(text: &str) -> Result<Kv> {
    let tokens = tokens(text)?;
    let mut at = 0;
    let root = block(&tokens, &mut at, true)?;
    Ok(root)
}

#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    Open,
    Close,
}

fn tokens(text: &str) -> Result<Vec<Token>> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            c if c.is_whitespace() || c == '\0' => {
                chars.next();
            }
            '{' => {
                chars.next();
                out.push(Token::Open);
            }
            '}' => {
                chars.next();
                out.push(Token::Close);
            }
            '/' => {
                chars.next();
                if chars.peek() == Some(&'/') {
                    for c in chars.by_ref() {
                        if c == '\n' {
                            break;
                        }
                    }
                } else {
                    out.push(Token::Word("/".into()));
                }
            }
            // A condition ("[$WIN32]"): passed over.
            '[' => {
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                }
            }
            '"' => {
                chars.next();
                let mut s = String::new();
                loop {
                    match chars.next() {
                        None => bail!("a KeyValues string wasn't closed"),
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(c) => s.push(c),
                            None => bail!("a KeyValues string wasn't closed"),
                        },
                        Some(c) => s.push(c),
                    }
                }
                out.push(Token::Word(s));
            }
            _ => {
                let mut s = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() || matches!(c, '{' | '}' | '"') {
                        break;
                    }
                    s.push(c);
                    chars.next();
                }
                out.push(Token::Word(s));
            }
        }
    }
    Ok(out)
}

fn block(tokens: &[Token], at: &mut usize, top: bool) -> Result<Kv> {
    let mut kv = Kv::default();
    loop {
        match tokens.get(*at) {
            None if top => return Ok(kv),
            None => bail!("a KeyValues block wasn't closed"),
            Some(Token::Close) if !top => {
                *at += 1;
                return Ok(kv);
            }
            Some(Token::Close) | Some(Token::Open) => bail!("KeyValues out of order"),
            Some(Token::Word(key)) => {
                *at += 1;
                match tokens.get(*at) {
                    Some(Token::Open) => {
                        *at += 1;
                        let child = block(tokens, at, false)?;
                        kv.children.push((key.clone(), child));
                    }
                    Some(Token::Word(v)) => {
                        *at += 1;
                        kv.children.push((key.clone(), Kv::text_of(v.clone())));
                    }
                    _ => bail!("a KeyValues key ({key}) without a value"),
                }
            }
        }
    }
}

/// The binary form (its numbers written as text).
pub fn parse_binary(b: &[u8]) -> Result<Kv> {
    let mut at = 0;
    let kv = binary_block(b, &mut at)?;
    Ok(kv)
}

fn cstr(b: &[u8], at: &mut usize) -> Result<String> {
    let Some(end) = b[*at..].iter().position(|c| *c == 0) else {
        bail!("binary KeyValues ended inside a name");
    };
    let s = String::from_utf8_lossy(&b[*at..*at + end]).into_owned();
    *at += end + 1;
    Ok(s)
}

fn take<'a>(b: &'a [u8], at: &mut usize, n: usize) -> Result<&'a [u8]> {
    let Some(v) = b.get(*at..*at + n) else {
        bail!("binary KeyValues ended inside a value");
    };
    *at += n;
    Ok(v)
}

fn binary_block(b: &[u8], at: &mut usize) -> Result<Kv> {
    let mut kv = Kv::default();
    loop {
        let Some(&kind) = b.get(*at) else {
            return Ok(kv);
        };
        *at += 1;
        // The end of a block.
        if kind == 8 || kind == 11 {
            return Ok(kv);
        }
        let name = cstr(b, at)?;
        let value = match kind {
            0 => binary_block(b, at)?,
            1 => Kv::text_of(cstr(b, at)?),
            2 => Kv::text_of(i32::from_le_bytes(take(b, at, 4)?.try_into()?).to_string()),
            3 => Kv::text_of(f32::from_le_bytes(take(b, at, 4)?.try_into()?).to_string()),
            4 | 6 => Kv::text_of(u32::from_le_bytes(take(b, at, 4)?.try_into()?).to_string()),
            5 => {
                // UTF-16, ended by a 0.
                let mut units = Vec::new();
                loop {
                    let u = u16::from_le_bytes(take(b, at, 2)?.try_into()?);
                    if u == 0 {
                        break;
                    }
                    units.push(u);
                }
                Kv::text_of(String::from_utf16_lossy(&units))
            }
            7 => Kv::text_of(u64::from_le_bytes(take(b, at, 8)?.try_into()?).to_string()),
            10 => Kv::text_of(i64::from_le_bytes(take(b, at, 8)?.try_into()?).to_string()),
            k => bail!("binary KeyValues of an unknown kind ({k})"),
        };
        kv.children.push((name, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_text_keyvalues() {
        let text = r#"
"appinfo"
{
	"appid"		"500140"
	// a comment
	"common" { "name" "Lamp \"Street\"" "oslist" "windows,linux" [$WIN32] }
	"depots"
	{
		"500141" { "manifests" { "public" { "gid" "123" } } }
		bare value
	}
}
"#;
        let kv = parse_text(text).unwrap();
        let app = kv.get("appinfo").unwrap();
        assert_eq!(app.num("appid"), Some(500140));
        assert_eq!(app.str_at(&["common", "name"]), Some("Lamp \"Street\""));
        assert_eq!(app.str_at(&["COMMON", "oslist"]), Some("windows,linux"));
        assert_eq!(
            app.str_at(&["depots", "500141", "manifests", "public", "gid"]),
            Some("123")
        );
        assert_eq!(app.str_at(&["depots", "bare"]), Some("value"));
        assert!(parse_text("\"a\" { \"b\" \"c\"").is_err());
    }

    #[test]
    fn reads_binary_keyvalues() {
        let mut b = vec![0u8];
        b.extend(b"1207\0");
        b.push(2);
        b.extend(b"packageid\0");
        b.extend(1207i32.to_le_bytes());
        b.push(0);
        b.extend(b"appids\0");
        b.push(2);
        b.extend(b"0\0");
        b.extend(500140i32.to_le_bytes());
        b.push(8);
        b.push(1);
        b.extend(b"name\0Lamp\0");
        b.push(7);
        b.extend(b"big\0");
        b.extend(u64::MAX.to_le_bytes());
        b.push(8);
        b.push(8);
        let kv = parse_binary(&b).unwrap();
        let p = kv.get("1207").unwrap();
        assert_eq!(p.num("packageid"), Some(1207));
        assert_eq!(
            p.get("appids").unwrap().values().collect::<Vec<_>>(),
            ["500140"]
        );
        assert_eq!(p.str("name"), Some("Lamp"));
        assert_eq!(p.num("big"), Some(u64::MAX));
    }
}
