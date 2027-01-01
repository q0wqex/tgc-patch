//! Minimal, strict RFC 8259 JSON parser and serializer with zero dependencies.
//! Numbers are stored verbatim as raw JSON tokens so round-tripping `app.asar`
//! headers preserves every numeric value without pulling in float-formatting crates.

use std::collections::BTreeMap;

pub type Map = BTreeMap<String, Value>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(Map),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(m) => m.get(key),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        match self {
            Value::Object(m) => m.get_mut(key),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Number(s) => s.parse::<u64>().ok(),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&Map> {
        match self {
            Value::Object(m) => Some(m),
            _ => None,
        }
    }

    pub fn as_object_mut(&mut self) -> Option<&mut Map> {
        match self {
            Value::Object(m) => Some(m),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a.as_slice()),
            _ => None,
        }
    }
}

impl From<u64> for Value {
    fn from(n: u64) -> Self {
        Value::Number(n.to_string())
    }
}

pub fn from_slice(bytes: &[u8]) -> Result<Value, String> {
    let mut p = Parser {
        bytes,
        pos: 0,
        depth: 0,
    };
    p.skip_ws();
    let v = p.parse_value()?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(format!("trailing bytes at offset {}", p.pos));
    }
    Ok(v)
}

pub fn to_vec_with_capacity(val: &Value, cap: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(cap);
    write_value(val, &mut out);
    out
}

#[cfg(test)]
pub fn to_vec(val: &Value) -> Vec<u8> {
    to_vec_with_capacity(val, 256)
}

const MAX_DEPTH: usize = 128;

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.bytes.get(self.pos).copied()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect_bytes(&mut self, lit: &[u8]) -> Result<(), String> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(format!("invalid literal at offset {}", self.pos))
        }
    }

    fn parse_value(&mut self) -> Result<Value, String> {
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err("unexpected EOF".to_string());
        };
        match b {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(Value::String),
            b't' => {
                self.expect_bytes(b"true")?;
                Ok(Value::Bool(true))
            }
            b'f' => {
                self.expect_bytes(b"false")?;
                Ok(Value::Bool(false))
            }
            b'n' => {
                self.expect_bytes(b"null")?;
                Ok(Value::Null)
            }
            b'-' | b'0'..=b'9' => self.parse_number().map(Value::Number),
            other => Err(format!(
                "unexpected byte 0x{other:02x} at offset {}",
                self.pos
            )),
        }
    }

    fn parse_object(&mut self) -> Result<Value, String> {
        if self.depth >= MAX_DEPTH {
            return Err("JSON nesting too deep".to_string());
        }
        self.depth += 1;
        self.pos += 1; // '{'
        let mut map = Map::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Value::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("expected object key at offset {}", self.pos));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bump() != Some(b':') {
                return Err(format!("expected ':' at offset {}", self.pos));
            }
            let val = self.parse_value()?;
            map.insert(key, val);
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => {
                    self.depth -= 1;
                    return Ok(Value::Object(map));
                }
                _ => return Err(format!("expected ',' or '}}' at offset {}", self.pos)),
            }
        }
    }

    fn parse_array(&mut self) -> Result<Value, String> {
        if self.depth >= MAX_DEPTH {
            return Err("JSON nesting too deep".to_string());
        }
        self.depth += 1;
        self.pos += 1; // '['
        let mut arr = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Value::Array(arr));
        }
        loop {
            arr.push(self.parse_value()?);
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b']') => {
                    self.depth -= 1;
                    return Ok(Value::Array(arr));
                }
                _ => return Err(format!("expected ',' or ']' at offset {}", self.pos)),
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| "truncated \\u escape".to_string())?;
        let mut v = 0u16;
        for &b in slice {
            let d = match b {
                b'0'..=b'9' => (b - b'0') as u16,
                b'a'..=b'f' => (b - b'a' + 10) as u16,
                b'A'..=b'F' => (b - b'A' + 10) as u16,
                _ => return Err(format!("invalid hex escape at offset {}", self.pos)),
            };
            v = (v << 4) | d;
        }
        self.pos += 4;
        Ok(v)
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.pos += 1; // opening '"'
        let mut out = String::new();
        let mut seg_start = self.pos;
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    let s = std::str::from_utf8(&self.bytes[seg_start..self.pos])
                        .map_err(|e| format!("invalid UTF-8 in string: {e}"))?;
                    out.push_str(s);
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    let s = std::str::from_utf8(&self.bytes[seg_start..self.pos])
                        .map_err(|e| format!("invalid UTF-8 in string: {e}"))?;
                    out.push_str(s);
                    self.pos += 1;
                    let esc = self.bump().ok_or_else(|| "truncated escape".to_string())?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let u = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&u) {
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return Err("unpaired high surrogate in JSON string".to_string());
                                }
                                self.pos += 2;
                                let lo = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&lo) {
                                    return Err("invalid low surrogate in JSON string".to_string());
                                }
                                let code = 0x10000
                                    + (((u as u32 - 0xD800) << 10) | (lo as u32 - 0xDC00));
                                let ch = char::from_u32(code)
                                    .ok_or_else(|| "invalid surrogate scalar".to_string())?;
                                out.push(ch);
                            } else if (0xDC00..=0xDFFF).contains(&u) {
                                return Err("unexpected low surrogate in JSON string".to_string());
                            } else {
                                let ch = char::from_u32(u as u32)
                                    .ok_or_else(|| "invalid unicode escape".to_string())?;
                                out.push(ch);
                            }
                        }
                        _ => return Err(format!("invalid escape '\\{}'", esc as char)),
                    }
                    seg_start = self.pos;
                }
                0x00..=0x1F => {
                    return Err(format!("unescaped control char at offset {}", self.pos));
                }
                _ => {
                    self.pos += 1;
                }
            }
        }
        Err("unterminated JSON string".to_string())
    }

    fn parse_number(&mut self) -> Result<String, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.bump() {
            Some(b'0') => {}
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("invalid number at offset {start}")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let fstart = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == fstart {
                return Err(format!("invalid fraction at offset {start}"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let estart = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == estart {
                return Err(format!("invalid exponent at offset {start}"));
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|e| format!("invalid number UTF-8: {e}"))?;
        Ok(s.to_string())
    }
}

fn write_string(s: &str, out: &mut Vec<u8>) {
    out.push(b'"');
    let bytes = s.as_bytes();
    let mut seg = 0;
    for (i, &b) in bytes.iter().enumerate() {
        let esc: Option<&[u8]> = match b {
            b'"' => Some(b"\\\""),
            b'\\' => Some(b"\\\\"),
            0x08 => Some(b"\\b"),
            0x0C => Some(b"\\f"),
            b'\n' => Some(b"\\n"),
            b'\r' => Some(b"\\r"),
            b'\t' => Some(b"\\t"),
            0x00..=0x1F => None, // handled below as \u00XX
            _ => continue,
        };
        out.extend_from_slice(&bytes[seg..i]);
        if let Some(e) = esc {
            out.extend_from_slice(e);
        } else {
            const HEX: &[u8; 16] = b"0123456789abcdef";
            out.extend_from_slice(&[
                b'\\',
                b'u',
                b'0',
                b'0',
                HEX[(b >> 4) as usize],
                HEX[(b & 0x0F) as usize],
            ]);
        }
        seg = i + 1;
    }
    out.extend_from_slice(&bytes[seg..]);
    out.push(b'"');
}

fn write_value(val: &Value, out: &mut Vec<u8>) {
    match val {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(true) => out.extend_from_slice(b"true"),
        Value::Bool(false) => out.extend_from_slice(b"false"),
        Value::Number(s) => out.extend_from_slice(s.as_bytes()),
        Value::String(s) => write_string(s, out),
        Value::Array(arr) => {
            out.push(b'[');
            for (i, v) in arr.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_value(v, out);
            }
            out.push(b']');
        }
        Value::Object(map) => {
            out.push(b'{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_string(k, out);
                out.push(b':');
                write_value(v, out);
            }
            out.push(b'}');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_complex_json() {
        let input = br#"{"a":1,"arr":[true,false,null,-2.5e+3,"hi\n\"\\/\u041f\u0440\uD83D\uDE00"],"b":{"x":0}}"#;
        let parsed = from_slice(input).expect("parse");
        assert_eq!(parsed.get("a").and_then(Value::as_u64), Some(1));
        let serialized = to_vec(&parsed);
        let reparsed = from_slice(&serialized).expect("reparse");
        assert_eq!(parsed, reparsed);
        match parsed.get("arr") {
            Some(Value::Array(a)) => {
                assert_eq!(a[4].as_str(), Some("hi\n\"\\/Пр\u{1F600}"));
            }
            _ => panic!("expected array"),
        }
    }

    #[test]
    fn rejects_invalid_json() {
        assert!(from_slice(b"").is_err());
        assert!(from_slice(b"{]").is_err());
        assert!(from_slice(b"{\"a\":1,}").is_err());
        assert!(from_slice(b"123 456").is_err());
        assert!(from_slice(b"\"\\uD800\"").is_err());
    }

    #[test]
    fn roundtrip_real_tgc_asar_header_if_present() {
        let Some(p) = crate::platform::default_asar_path() else {
            return;
        };
        use std::io::Read;
        let mut f = std::fs::File::open(p).expect("open asar");
        let mut hdr = [0u8; 16];
        f.read_exact(&mut hdr).expect("read hdr");
        let json_len = u32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]) as usize;
        let mut raw = vec![0u8; json_len];
        f.read_exact(&mut raw).expect("read json");
        let parsed = from_slice(&raw).expect("parse real asar header");
        let out = to_vec(&parsed);
        let reparsed = from_slice(&out).expect("reparse real asar header");
        assert_eq!(parsed, reparsed);
    }
}
