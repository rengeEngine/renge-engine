//! Shaders in the script editor: the same editor, with WGSL's colors,
//! brackets, comments and suggestions in place of Luau's, and the mistakes
//! that renge-render's custom_shader finds.

use std::cell::{Cell, RefCell};
use std::ops::Range;

use rbx_dom_weak::types::Ref;
use renge_core::doc::Document;
use renge_core::shader_class as class;
use renge_engine::runtime::{DiagSeverity, ScriptDiag};
use renge_render::custom_shader::check;

use super::analysis::AnalysisResult;
use super::autocomplete::{CompletionSpan, Item, ItemKind};
use super::Tok;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    /// The last answer, by what it was about.
    static LAST: RefCell<Option<(u64, AnalysisResult)>> = const { RefCell::new(None) };
    /// The open shader's parameters.
    static PARAMS: RefCell<Vec<(String, &'static str)>> = const { RefCell::new(Vec::new()) };
}

/// Whether the editor being drawn holds a shader.
pub fn on() -> bool {
    ON.get()
}

/// The editor is a shader's (or a script's again) until this drops.
pub struct Editing(bool);

impl Drop for Editing {
    fn drop(&mut self) {
        ON.set(self.0);
    }
}

pub fn editing(doc: &Document, r: Ref) -> Editing {
    let shader = is_shader(doc, r);
    if shader {
        PARAMS.set(class::params(doc, r).into_iter().map(|p| (p.name, p.kind.wgsl())).collect());
    }
    Editing(ON.replace(shader))
}

pub fn is_shader(doc: &Document, r: Ref) -> bool {
    doc.dom.get_by_ref(r).is_some_and(|i| i.class == class::CLASS)
}

/// What's wrong with the code, as the editor marks it.
pub fn analyze(src: &str, doc: &Document, r: Ref) -> AnalysisResult {
    use std::hash::{Hash, Hasher};
    let params = class::params(doc, r);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut h);
    params.iter().for_each(|p| (&p.name, p.kind).hash(&mut h));
    let key = h.finish();
    LAST.with_borrow_mut(|last| match last {
        Some((k, a)) if *k == key => a.clone(),
        _ => {
            let a = AnalysisResult { diags: diags(src, &params), ..Default::default() };
            *last = Some((key, a.clone()));
            a
        }
    })
}

fn diags(src: &str, params: &[class::Param]) -> Vec<ScriptDiag> {
    let Err(m) = check::check(src, params) else { return Vec::new() };
    let line = (m.line as usize).max(1);
    let text = src.split('\n').nth(line - 1).unwrap_or("");
    // (columns are bytes here; a mark never leaves its line)
    let start = src.split('\n').take(line - 1).map(|l| l.len() + 1).sum::<usize>();
    let col = m.from.saturating_sub(start).min(text.len());
    let end = m.to.saturating_sub(start).clamp(col, text.len());
    vec![ScriptDiag {
        severity: DiagSeverity::Error,
        line,
        col: col + 1,
        end_line: line,
        end_col: end.max(col + 1) + 1,
        message: m.message,
    }]
}

const KEYWORDS: &[&str] = &[
    "alias", "break", "case", "const", "continue", "continuing", "default", "diagnostic", "discard", "else", "enable", "fn", "for", "if", "let", "loop",
    "override", "return", "struct", "switch", "var", "while",
];

const TYPES: &[&str] = &[
    "array", "atomic", "bool", "f16", "f32", "function", "i32", "mat2x2", "mat2x2f", "mat2x3", "mat3x2", "mat3x3", "mat3x3f", "mat4x3", "mat4x4", "mat4x4f",
    "private", "ptr", "sampler", "texture_2d", "u32", "vec2", "vec2f", "vec2i", "vec2u", "vec3", "vec3f", "vec3i", "vec3u", "vec4", "vec4f", "vec4i", "vec4u",
];

const FUNCTIONS: &[&str] = &[
    "abs", "acos", "all", "any", "asin", "atan", "atan2", "ceil", "clamp", "cos", "cosh", "cross", "degrees", "determinant", "distance", "dot", "dpdx", "dpdy",
    "exp", "exp2", "floor", "fract", "fwidth", "length", "log", "log2", "max", "min", "mix", "modf", "normalize", "pow", "radians", "reflect", "refract",
    "round", "saturate", "select", "sign", "sin", "sinh", "smoothstep", "sqrt", "step", "tan", "tanh", "transpose", "trunc",
];

/// Colors for `src[from..to]`.
pub fn colors(src: &str, from: usize, to: usize) -> Vec<(Range<usize>, Tok)> {
    split(src, to)
        .into_iter()
        .filter(|(r, _)| r.end > from)
        .map(|(r, kind)| {
            let word = &src[r.clone()];
            let after = src[r.end..to].trim_start_matches([' ', '\t']);
            let before = src[..r.start].trim_end_matches([' ', '\t']);
            let tok = match kind {
                Tok::Plain if !word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') => Tok::Plain,
                Tok::Plain if before.ends_with('.') => Tok::Property,
                Tok::Plain if before.ends_with('@') || KEYWORDS.contains(&word) => Tok::Keyword,
                Tok::Plain if matches!(word, "true" | "false") => Tok::BoolNil,
                Tok::Plain if TYPES.contains(&word) || matches!(word, "SurfaceInput" | "Surface" | "VertexInput" | "ScreenInput") => Tok::TypeAnnotation,
                Tok::Plain if after.starts_with('(') => Tok::FunctionCall,
                Tok::Plain if check::helpers().any(|h| h == word) => Tok::Global,
                Tok::Op if matches!(word, "(" | ")" | "[" | "]" | "{" | "}") => Tok::Bracket,
                k => k,
            };
            (r.start.max(from)..r.end, tok)
        })
        .collect()
}

/// Every byte of the code as comments, numbers, words (`Plain`) and single
/// signs (`Op`): what indenting and bracket matching read.
pub fn split(src: &str, to: usize) -> Vec<(Range<usize>, Tok)> {
    let b = &src.as_bytes()[..to];
    let mut out = Vec::new();
    let mut i = 0;
    while i < to {
        let start = i;
        let c = b[i];
        let run = |mut i: usize, f: &dyn Fn(u8) -> bool| {
            while i < to && f(b[i]) {
                i += 1;
            }
            i
        };
        let tok = if b[i..].starts_with(b"//") {
            i = run(i, &|c| c != b'\n');
            Tok::Comment
        } else if b[i..].starts_with(b"/*") {
            let mut depth = 0usize;
            while i < to {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            i = i.min(to);
            Tok::Comment
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            i = run(i, &|c| c.is_ascii_alphanumeric() || c == b'.');
            Tok::Num
        } else if c.is_ascii_alphabetic() || c == b'_' {
            i = run(i, &|c| c.is_ascii_alphanumeric() || c == b'_');
            Tok::Plain
        } else if c.is_ascii_whitespace() || !c.is_ascii() {
            i = run(i, &|c| c.is_ascii_whitespace() || !c.is_ascii());
            Tok::Plain
        } else {
            i += 1;
            Tok::Op
        };
        out.push((start..i, tok));
    }
    out
}

/// The fields of a struct of the prelude, with their types.
fn fields(name: &str) -> Vec<(&'static str, &'static str)> {
    let Some((_, rest)) = check::prelude().split_once(&format!("struct {name} {{")) else { return Vec::new() };
    let body = rest.split('}').next().unwrap_or("");
    body.lines().filter_map(|l| l.trim().trim_end_matches(',').split_once(": ")).collect()
}

/// What could be meant at `at`.
pub fn complete(src: &str, at: usize, manual: bool) -> Option<(CompletionSpan, Vec<Item>)> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let start = src[..at].rfind(|c| !word(c)).map_or(0, |p| p + src[p..].chars().next().map_or(1, char::len_utf8));
    let prefix = &src[start..at];
    if split(src, src.len()).iter().any(|(r, t)| r.contains(&at.saturating_sub(1)) && matches!(t, Tok::Comment | Tok::Num)) {
        return None;
    }
    let mut found: Vec<(String, ItemKind, String)> = Vec::new();
    if let Some(head) = src[..start].strip_suffix('.') {
        let of = &head[head.trim_end_matches(word).len()..];
        if of.is_empty() {
            return None;
        }
        if of == "params" {
            PARAMS.with_borrow(|p| found.extend(p.iter().map(|(n, t)| (n.clone(), ItemKind::Field, format!("{n}: {t}")))));
        } else {
            // (`name: Type` of the function it's in, else what makes a Surface)
            let whole = |w: &str| head.rmatch_indices(w).map(|(p, _)| p).find(|p| !head[p + w.len()..].starts_with(word) && !head[..*p].ends_with(word));
            let typed = |t: &str| whole(&format!("{of}: {t}")).max(whole(&format!("{of}:{t}")));
            let kind = ["SurfaceInput", "VertexInput", "ScreenInput", "Surface"].into_iter().max_by_key(|t| typed(t));
            let made = head.contains(&format!("{of} = part_surface("));
            let kind = match kind {
                _ if made => "Surface",
                Some(k) if typed(k).is_some() => k,
                _ => return None,
            };
            found.extend(fields(kind).into_iter().map(|(n, t)| (n.to_owned(), ItemKind::Field, format!("{n}: {t}"))));
        }
    } else {
        if prefix.is_empty() && !manual || prefix.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let engine: std::collections::HashSet<&str> = check::helpers().collect();
        for (r, t) in split(src, src.len()) {
            let w = &src[r.clone()];
            if t == Tok::Plain && r.start != start && w.starts_with(|c: char| c.is_ascii_alphabetic()) && ![KEYWORDS, TYPES, FUNCTIONS].iter().any(|l| l.contains(&w)) && !engine.contains(w) {
                found.push((w.to_owned(), ItemKind::Local, String::new()));
            }
        }
        for name in engine {
            let line = check::prelude().lines().find(|l| l.strip_prefix("fn ").is_some_and(|l| l.strip_prefix(name).is_some_and(|l| l.starts_with('('))));
            let detail = line.map_or(String::new(), |l| l.trim_end_matches(" {").to_owned());
            found.push((name.to_owned(), if line.is_some() { ItemKind::Function } else { ItemKind::Global }, detail));
        }
        for (list, kind) in [(FUNCTIONS, ItemKind::Function), (TYPES, ItemKind::Type), (KEYWORDS, ItemKind::Keyword)] {
            found.extend(list.iter().map(|w| ((*w).to_owned(), kind, String::new())));
        }
    }
    let mut items: Vec<(i32, Item)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (label, kind, detail) in found {
        let Some(score) = super::autocomplete::match_score(&label, prefix) else { continue };
        if label != prefix && seen.insert(label.clone()) {
            items.push((score, Item { insert_text: label.clone(), label, kind, detail, deprecated: false, sort_boost: 0, replace_start: None, also: None }));
        }
    }
    items.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.label.cmp(&y.label)));
    items.truncate(100);
    let word_end = src[at..].find(|c| !word(c)).map_or(src.len(), |p| at + p);
    Some((CompletionSpan { replace_start: start, cursor: at, word_end, prefix: prefix.to_owned() }, items.into_iter().map(|(_, i)| i).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<(&str, Tok)> {
        colors(src, 0, src.len()).into_iter().map(|(r, t)| (&src[r], t)).filter(|(w, _)| !w.trim().is_empty()).collect()
    }

    #[test]
    fn a_shader_has_its_own_colors() {
        let k = kinds("fn surface(in: SurfaceInput) -> Surface { // é\n let a = noise(in.uv * 2.5); /* x /* y */ z */ return true;");
        for want in [
            ("fn", Tok::Keyword),
            ("surface", Tok::FunctionCall),
            ("SurfaceInput", Tok::TypeAnnotation),
            ("// é", Tok::Comment),
            ("uv", Tok::Property),
            ("2.5", Tok::Num),
            ("/* x /* y */ z */", Tok::Comment),
            ("true", Tok::BoolNil),
            ("{", Tok::Bracket),
        ] {
            assert!(k.contains(&want), "{want:?} not in {k:?}");
        }
        // Whatever is typed, every byte is there once and nothing panics.
        for src in ["/*", "/* é", "*/", "\u{0}é/", ".5.x", "a.", "/"] {
            let all = split(src, src.len());
            assert_eq!(all.iter().map(|(r, _)| r.len()).sum::<usize>(), src.len(), "{src:?}");
        }
    }

    #[test]
    fn a_mistake_is_marked_where_it_is() {
        let d = diags("// é\nfn surface(in: SurfaceInput) -> Surface {\n    let a = 1.0;\n    return b;\n}\n", &[]);
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].line, d[0].col, d[0].end_line, d[0].end_col), (4, 12, 4, 13), "{d:?}");
        assert!(diags(class::starter(false).source, &class::starter(false).params()).is_empty());
    }

    #[test]
    fn suggestions_know_the_inputs_and_the_attributes() {
        PARAMS.set(vec![("Speed".into(), "f32")]);
        let at = |src: &str| {
            let p = src.find('|').unwrap();
            let items = complete(&src.replace('|', ""), p, false).map_or(Vec::new(), |c| c.1);
            items.into_iter().map(|i| i.label).collect::<Vec<_>>()
        };
        assert_eq!(at("let a = params.|;"), ["Speed"]);
        assert!(at("fn surface(in: SurfaceInput) -> Surface { return in.wo| }").contains(&"world_position".to_owned()));
        assert!(!at("fn surface(in: SurfaceInput) -> Surface { return in.|").contains(&"emission".to_owned()));
        assert!(at("fn a(s: Surface) -> f32 { return s.|").contains(&"emission".to_owned()));
        assert!(at("fn screen(in: ScreenInput) -> vec4f { in.|").contains(&"pixel".to_owned()));
        assert!(at("fn surface(in: SurfaceInput) -> Surface { var out = part_surface(in); out.|").contains(&"emission".to_owned()));
        assert_eq!(at("let a = noi|")[0], "noise");
        assert!(at("// noi|").is_empty() && at("é|").is_empty() && at("1.|").is_empty() && at("é.|").is_empty() && at(".|").is_empty());
    }
}
