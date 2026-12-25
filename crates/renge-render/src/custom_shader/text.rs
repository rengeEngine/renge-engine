//! Shader code as words and signs: enough of WGSL to find a mistake's place,
//! give a game's names their own ending and stop its loops.

use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Word,
    Number,
    Sign,
}

#[derive(Debug, Clone, Copy)]
pub struct Token<'a> {
    pub kind: Kind,
    pub text: &'a str,
    pub at: usize,
}

impl Token<'_> {
    pub fn end(&self) -> usize {
        self.at + self.text.len()
    }
}

/// The code without spaces and comments. An unclosed `/*` is an error at
/// its place.
pub fn tokens(src: &str) -> Result<Vec<Token<'_>>, usize> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &src[i..];
        let c = rest.chars().next().unwrap_or(' ');
        let start = i;
        if c.is_whitespace() || c == '\0' || c == '\u{feff}' {
            i += c.len_utf8();
        } else if rest.starts_with("//") {
            i += rest.find(['\n', '\r']).unwrap_or(rest.len());
        } else if rest.starts_with("/*") {
            let mut depth = 0;
            loop {
                let rest = &bytes[i..];
                if rest.starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if rest.starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else if rest.is_empty() {
                    return Err(start);
                } else {
                    i += 1;
                }
            }
        } else if c.is_ascii_digit() || (c == '.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            // (a sign belongs to a number only after its e: 1.5e-3)
            i += 1;
            while let Some(&b) = bytes.get(i) {
                let exponent = matches!(b, b'+' | b'-') && matches!(bytes[i - 1], b'e' | b'E') && !rest.starts_with("0x");
                if !(b.is_ascii_alphanumeric() || b == b'.' || exponent) {
                    break;
                }
                i += 1;
            }
            out.push(Token { kind: Kind::Number, text: &src[start..i], at: start });
        } else if c.is_alphanumeric() || c == '_' {
            i += rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
            out.push(Token { kind: Kind::Word, text: &src[start..i], at: start });
        } else {
            i += c.len_utf8();
            out.push(Token { kind: Kind::Sign, text: &src[start..i], at: start });
        }
    }
    Ok(out)
}

/// The names the code gives at its top level: functions, structs, constants.
pub fn top_names<'a>(tokens: &[Token<'a>]) -> Vec<Token<'a>> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i].text {
            "{" | "(" | "[" => depth += 1,
            "}" | ")" | "]" => depth -= 1,
            "fn" | "struct" | "alias" | "const" | "override" | "var" | "let" if depth == 0 => {
                let mut k = i + 1;
                // var<private> name
                if tokens.get(k).is_some_and(|t| t.text == "<") {
                    while tokens.get(k).is_some_and(|t| t.text != ">") {
                        k += 1;
                    }
                    k += 1;
                }
                if let Some(t) = tokens.get(k).filter(|t| t.kind == Kind::Word) {
                    out.push(*t);
                }
                i = k;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// `src` with `ending` after each of `names` where it means the top-level
/// thing (not a field, an attribute or a struct's member). `after_loop` is
/// put at the start of every loop's body. Lines keep their numbers.
pub fn rewrite(src: &str, names: &HashSet<&str>, ending: &str, after_loop: Option<&str>) -> String {
    let Ok(tokens) = tokens(src) else { return src.to_owned() };
    let mut out = String::with_capacity(src.len() + src.len() / 4);
    let mut from = 0;
    // The bracket depth a struct's members are at, while in one.
    let (mut depth, mut members) = (0i32, None);
    let mut struct_next = false;
    // A loop whose `{` is still to come: the depth its header is at.
    let mut loop_at: Option<i32> = None;
    for (i, t) in tokens.iter().enumerate() {
        let before = i.checked_sub(1).map_or("", |k| tokens[k].text);
        let after = tokens.get(i + 1).map_or("", |t| t.text);
        match t.text {
            "{" | "(" | "[" => {
                depth += 1;
                if t.text == "{" {
                    if std::mem::take(&mut struct_next) {
                        members = Some(depth);
                    } else if loop_at == Some(depth - 1) {
                        loop_at = None;
                        if let Some(add) = after_loop {
                            out.push_str(&src[from..t.end()]);
                            out.push_str(add);
                            from = t.end();
                        }
                    }
                }
            }
            "}" | ")" | "]" => {
                if members == Some(depth) {
                    members = None;
                }
                depth -= 1;
            }
            "struct" => struct_next = true,
            "loop" | "for" | "while" if t.kind == Kind::Word && before != "." => loop_at = Some(depth),
            _ if t.kind == Kind::Word && names.contains(t.text) => {
                let member = members == Some(depth) && after == ":";
                if before != "." && before != "@" && !member {
                    out.push_str(&src[from..t.end()]);
                    out.push_str(ending);
                    from = t.end();
                }
            }
            _ => {}
        }
    }
    out.push_str(&src[from..]);
    out
}

/// Line and column (from 1, in letters) of byte `at`.
pub fn place(src: &str, at: usize) -> (u32, u32) {
    let at = src.floor_char_boundary(at.min(src.len()));
    let before = &src[..at];
    let line = before.matches('\n').count() as u32 + 1;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, before[start..].chars().count() as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_get_their_ending_only_where_they_mean_the_top_level_thing() {
        let src = "struct A { noise: f32 }\nfn noise(p: f32) -> f32 { let q = a.noise; /* noise */ return noise(q); } // noise\n";
        let names = HashSet::from(["noise", "A"]);
        assert_eq!(
            rewrite(src, &names, "_x", None),
            "struct A_x { noise: f32 }\nfn noise_x(p: f32) -> f32 { let q = a.noise; /* noise */ return noise_x(q); } // noise\n"
        );
    }

    #[test]
    fn every_loop_gets_its_stop() {
        let src = "fn f() { for (var i = 0; i < 3; i++) { if (i > 1) { g(); } } while a[1] < b { loop { break; } } }";
        assert_eq!(
            rewrite(src, &HashSet::new(), "", Some("S")),
            "fn f() { for (var i = 0; i < 3; i++) {S if (i > 1) { g(); } } while a[1] < b {S loop {S break; } } }"
        );
    }

    #[test]
    fn numbers_comments_and_odd_letters_are_read() {
        let t: Vec<&str> = tokens("1.5e-3+x/*a/*b*/c*/ é 0x1e+2 .5").unwrap().iter().map(|t| t.text).collect();
        assert_eq!(t, ["1.5e-3", "+", "x", "é", "0x1e", "+", "2", ".5"]);
        assert_eq!(tokens("fn a() { /* open").unwrap_err(), 9);
        assert_eq!(place("ab\né x", 6), (2, 3));
        assert_eq!(top_names(&tokens("var<private> a: i32; fn b() { const c = 1; } const d = 2;").unwrap()).iter().map(|t| t.text).collect::<Vec<_>>(), ["a", "b", "d"]);
    }
}
