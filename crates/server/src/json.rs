//! JSON justo para esta API: lector estricto y escritor.

use std::fmt::{self, Display, Write};

#[derive(Debug, Clone, PartialEq)]
pub enum Json { Null, Bool(bool), Num(f64), Str(String), Arr(Vec<Json>), Obj(Vec<(String, Json)>) }

impl Json {
    pub fn get(&self, k: &str) -> &Json {
        match self { Json::Obj(v) => v.iter().find(|e| e.0 == k).map_or(&Json::Null, |e| &e.1), _ => &Json::Null }
    }
    pub fn str(&self) -> &str { if let Json::Str(s) = self { s } else { "" } }
    pub fn uint(&self) -> Option<u32> {
        match self { Json::Num(n) if *n >= 0.0 && *n <= u32::MAX as f64 && n.fract() == 0.0 => Some(*n as u32), _ => None }
    }
    pub fn items(&self) -> &[Json] { if let Json::Arr(v) = self { v } else { &[] } }

    pub fn parse(s: &str) -> Option<Json> {
        let mut p = Parser { s, i: 0 };
        let v = p.value(0)?;
        p.space();
        (p.i == s.len()).then_some(v)
    }
}

struct Parser<'a> { s: &'a str, i: usize }

impl Parser<'_> {
    fn peek(&self) -> Option<u8> { self.s.as_bytes().get(self.i).copied() }
    fn space(&mut self) { while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) { self.i += 1; } }
    fn eat(&mut self, c: u8) -> bool { self.space(); let y = self.peek() == Some(c); self.i += y as usize; y }
    fn word(&mut self, w: &str, v: Json) -> Option<Json> { self.s[self.i..].starts_with(w).then(|| { self.i += w.len(); v }) }

    fn value(&mut self, depth: u8) -> Option<Json> {
        if depth > 32 { return None; }
        self.space();
        match self.peek()? {
            b'"' => self.string().map(Json::Str),
            b'{' => {
                self.i += 1;
                let mut v = Vec::new();
                if self.eat(b'}') { return Some(Json::Obj(v)); }
                loop {
                    self.space();
                    let k = self.string()?;
                    if !self.eat(b':') { return None; }
                    v.push((k, self.value(depth + 1)?));
                    if self.eat(b'}') { return Some(Json::Obj(v)); }
                    if !self.eat(b',') { return None; }
                }
            }
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                if self.eat(b']') { return Some(Json::Arr(v)); }
                loop {
                    v.push(self.value(depth + 1)?);
                    if self.eat(b']') { return Some(Json::Arr(v)); }
                    if !self.eat(b',') { return None; }
                }
            }
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'n' => self.word("null", Json::Null),
            _ => {
                let from = self.i;
                while matches!(self.peek(), Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) { self.i += 1; }
                self.s[from..self.i].parse().ok().filter(|n: &f64| n.is_finite()).map(Json::Num)
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        if self.peek()? != b'"' { return None; }
        self.i += 1;
        let mut out = String::new();
        loop {
            let rest = &self.s[self.i..];
            let end = rest.find(['"', '\\'])?;
            out.push_str(&rest[..end]);
            self.i += end + 1;
            if rest.as_bytes()[end] == b'"' { return Some(out); }
            let c = self.peek()?;
            self.i += 1;
            out.push(match c {
                b'n' => '\n', b't' => '\t', b'r' => '\r', b'b' => '\u{8}', b'f' => '\u{c}',
                b'"' | b'\\' | b'/' => c as char,
                b'u' => {
                    let a = self.hex()?;
                    if (0xD800..0xDC00).contains(&a) {
                        if !self.s[self.i..].starts_with("\\u") { return None; }
                        self.i += 2;
                        let b = self.hex()?;
                        if !(0xDC00..0xE000).contains(&b) { return None; }
                        char::from_u32(0x10000 + ((a - 0xD800) << 10) + (b - 0xDC00))?
                    } else { char::from_u32(a)? }
                }
                _ => return None,
            });
        }
    }

    fn hex(&mut self) -> Option<u32> {
        let h = self.s.get(self.i..self.i + 4).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }
}

impl Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Json::Null => f.write_str("null"),
            Json::Bool(b) => write!(f, "{b}"),
            Json::Num(n) => write!(f, "{n}"),
            Json::Str(s) => quote(f, s),
            Json::Arr(v) => {
                f.write_char('[')?;
                for (i, x) in v.iter().enumerate() { if i > 0 { f.write_char(',')?; } x.fmt(f)?; }
                f.write_char(']')
            }
            Json::Obj(v) => {
                f.write_char('{')?;
                for (i, (k, x)) in v.iter().enumerate() {
                    if i > 0 { f.write_char(',')?; }
                    quote(f, k)?;
                    f.write_char(':')?;
                    x.fmt(f)?;
                }
                f.write_char('}')
            }
        }
    }
}

fn quote(f: &mut fmt::Formatter<'_>, s: &str) -> fmt::Result {
    f.write_char('"')?;
    for c in s.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            c if (c as u32) < 0x20 => write!(f, "\\u{:04x}", c as u32)?,
            c => f.write_char(c)?,
        }
    }
    f.write_char('"')
}

impl From<bool> for Json { fn from(v: bool) -> Self { Json::Bool(v) } }
impl From<&str> for Json { fn from(v: &str) -> Self { Json::Str(v.into()) } }
impl From<String> for Json { fn from(v: String) -> Self { Json::Str(v) } }
impl From<u32> for Json { fn from(v: u32) -> Self { Json::Num(v.into()) } }
impl From<usize> for Json { fn from(v: usize) -> Self { Json::Num(v as f64) } }
impl From<i64> for Json { fn from(v: i64) -> Self { Json::Num(v as f64) } }
impl<T: Into<Json>> From<Option<T>> for Json { fn from(v: Option<T>) -> Self { v.map_or(Json::Null, Into::into) } }
impl<T: Into<Json>> From<Vec<T>> for Json { fn from(v: Vec<T>) -> Self { Json::Arr(v.into_iter().map(Into::into).collect()) } }

#[macro_export]
macro_rules! obj { ($($k:ident : $v:expr),* $(,)?) => { $crate::json::Json::Obj(vec![$((stringify!($k).to_string(), $crate::json::Json::from($v))),*]) } }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let s = r#"{"a":[1,-2.5,true,null],"ñ":"l\n\"\\","e":{}}"#;
        assert_eq!(Json::parse(s).unwrap().to_string(), s);
        assert_eq!(Json::parse(r#""\ud83d\ude00\u00e1""#).unwrap().str(), "😀á");
    }

    #[test]
    fn rejects_garbage() {
        for s in ["", "{", "[1,]", "{\"a\"}", "1 2", "\"\\ud83d\"", "nul", "\"\\u+123\"", &"[".repeat(99)] {
            assert!(Json::parse(s).is_none(), "{s}");
        }
    }
}
