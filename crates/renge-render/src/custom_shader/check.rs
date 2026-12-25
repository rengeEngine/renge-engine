//! Reads a game's shader before any graphics driver does: whether it's
//! valid, what it needs, and a message with the line for a mistake.

use std::collections::{HashMap, HashSet};

use egui_wgpu::wgpu::naga;
use naga::{Expression, Function, Handle, Module, Span, Statement};
use renge_core::mech;
use renge_core::shader_class::{Param, ParamKind};

use super::text::{self, Kind, Token};

const PRELUDE: &str = include_str!("prelude.wgsl");
const STAND_INS: &str = include_str!("check.wgsl");

/// A mistake and where it is in the game's own code (lines and columns from 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistake {
    pub line: u32,
    pub column: u32,
    /// The bytes of the code it's about.
    pub from: usize,
    pub to: usize,
    pub message: String,
}

impl std::fmt::Display for Mistake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}, column {}: {}", self.line, self.column, self.message)
    }
}

/// What a shader that passed does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Checked {
    pub surface: bool,
    pub vertex: bool,
    pub screen: bool,
    /// `surface` sets its alpha: drawn see-through.
    pub blends: bool,
    /// `surface` leaves pixels out (`discard`).
    pub discards: bool,
    /// Its picture changes by itself (`TIME`).
    pub uses_time: bool,
    /// `screen` reads how far things are.
    pub uses_distance: bool,
    /// Bit k: reads Texture k+1.
    pub textures: u8,
    /// Steps in one turn of its heaviest loop.
    pub turn: u32,
}

impl Checked {
    /// How many turns all its loops together get.
    pub fn turns(&self) -> u32 {
        (mech::SHADER_LOOP_STEPS / self.turn.max(1)).clamp(1, mech::SHADER_LOOP_TURNS)
    }

    /// Its shadow is more than the part's own shape.
    pub fn holes(&self) -> bool {
        self.discards || self.blends
    }
}

/// The parameters the code sees: names the language keeps for itself are left out.
pub fn usable(params: &[Param]) -> impl Iterator<Item = &Param> {
    let kept: HashSet<&str> = naga::keywords::wgsl::RESERVED.iter().copied().collect();
    params.iter().filter(move |p| !kept.contains(p.name.as_str())).take(mech::SHADER_PARAMS)
}

/// `struct Params` for these attributes.
pub fn params_struct(params: &[Param]) -> String {
    let mut out = String::from("struct Params { rg_none: f32");
    for p in usable(params) {
        out.push_str(&format!(", {}: {}", p.name, p.kind.wgsl()));
    }
    out.push_str(" };\nvar<private> params: Params;\n");
    out
}

/// Checks `src`. Runs on a thread of its own with room for the parser, and
/// never panics whatever the text is.
pub fn check(src: &str, params: &[Param]) -> Result<Checked, Mistake> {
    let run = || {
        std::panic::catch_unwind(|| check_here(src, params))
            .unwrap_or_else(|_| Err(whole(src, "This code can't be read. Try taking parts of it out to find which one.")))
    };
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .name("renge-shader-check".into())
            .stack_size(2 * crate::SHADER_STACK_SIZE)
            .spawn_scoped(s, run)
            .ok()
            .and_then(|t| t.join().ok())
            .unwrap_or_else(|| Err(whole(src, "There's no memory left to check this shader.")))
    })
}

fn mistake(src: &str, from: usize, to: usize, message: impl Into<String>) -> Mistake {
    // (a place past the end, or in what's added after the code, is its last line)
    let last = src.trim_end().len();
    let (from, to) = if from >= last { (last.saturating_sub(1), last) } else { (from, to.clamp(from, src.len())) };
    let from = src.floor_char_boundary(from);
    let (line, column) = text::place(src, from);
    Mistake { line, column, from, to: src.ceil_char_boundary(to), message: message.into() }
}

fn whole(src: &str, message: &str) -> Mistake {
    mistake(src, 0, 0, message)
}

fn at_token(src: &str, t: &Token, message: impl Into<String>) -> Mistake {
    mistake(src, t.at, t.end(), message)
}

const HOW_TO_START: &str = "There's nothing to draw yet. Write fn surface(in: SurfaceInput) -> Surface for a part, or fn screen(in: ScreenInput) -> vec4f for the whole picture.";

fn check_here(src: &str, params: &[Param]) -> Result<Checked, Mistake> {
    if src.len() > mech::SHADER_SOURCE_MAX {
        return Err(whole(src, &format!("This shader is too long: {} KB, and {} KB is the most.", src.len().div_ceil(1024), mech::SHADER_SOURCE_MAX / 1024)));
    }
    let tokens = text::tokens(src).map_err(|at| mistake(src, at, at + 2, "This /* comment is never closed with */."))?;
    if tokens.is_empty() {
        return Err(whole(src, HOW_TO_START));
    }
    shape(src, &tokens)?;

    // The user's code first, so that places in it are places in the whole.
    let lead = "diagnostic(off, derivative_uniformity);";
    let full = format!("{lead}{src}\n{}{PRELUDE}{STAND_INS}", params_struct(params));
    let module = naga::front::wgsl::parse_str(&full).map_err(|e| {
        let spans: Vec<(usize, usize)> = e.labels().filter_map(|(s, _)| s.to_range()).map(|r| (r.start, r.end)).collect();
        // (the label in the user's code, when one is: a name used twice points at both)
        let inside = |&(from, _): &(usize, usize)| from >= lead.len() && from < lead.len() + src.len();
        let (from, to) = spans.iter().copied().find(inside).or(spans.first().copied()).unwrap_or((0, 0));
        let (from, to) = (from.saturating_sub(lead.len()), to.saturating_sub(lead.len()));
        let word = src.get(from..to).unwrap_or("");
        let label = e.labels().next().map(|(_, l)| l.to_owned()).unwrap_or_default();
        mistake(src, from, to, say(e.message(), &label, word, params))
    })?;
    let here = |s: Span| s.to_range().and_then(|r| (r.start >= lead.len() && r.start < lead.len() + src.len()).then(|| (r.start - lead.len(), r.end - lead.len())));

    let look = Look { src, module: &module, here: &here };
    let mut found = look.functions()?;
    look.memory()?;
    found.turn = look.steps()?;
    let mut validator = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty());
    validator.validate(&module).map_err(|e| {
        // (the whole function is among them)
        let (from, to) = e.spans().filter_map(|(s, _)| here(*s)).min_by_key(|(from, to)| to - from).unwrap_or((0, 0));
        if let Some(why) = types_differ(&module, e.as_inner()) {
            return mistake(src, from, to, why);
        }
        let mut why = e.as_inner().to_string();
        let mut source = std::error::Error::source(e.as_inner());
        while let Some(s) = source {
            why = s.to_string();
            source = s.source();
        }
        mistake(src, from, to, say(&why, "", src.get(from..to).unwrap_or(""), params))
    })?;

    let word = |w: &str| tokens.iter().any(|t| t.kind == Kind::Word && t.text == w);
    found.uses_time = word("TIME");
    found.uses_distance = ["scene_distance", "scene_position", "distance"].into_iter().any(word);
    for k in 0..4 {
        if word(&format!("texture{}", k + 1)) || word(&format!("texture{}_level", k + 1)) {
            found.textures |= 1 << k;
        }
    }
    found.blends |= found.surface && writes_alpha(&tokens);
    Ok(found)
}

/// Two types that don't go together, by the names the code has for them.
fn types_differ(module: &Module, e: &naga::valid::ValidationError) -> Option<String> {
    use naga::valid::{CallError, ExpressionError, FunctionError, ValidationError};
    use naga::TypeInner as Ti;
    let ValidationError::Function { handle, source, .. } = e else { return None };
    let f = &module.functions[*handle];
    let scalar = |s: naga::Scalar| match s.kind {
        naga::ScalarKind::Bool => "bool",
        naga::ScalarKind::Sint => "i32",
        naga::ScalarKind::Uint => "u32",
        _ => "f32",
    };
    let vector = |size: naga::VectorSize, s: naga::Scalar| format!("vec{}{}", size as u8, if s.kind == naga::ScalarKind::Bool { "<bool>" } else { &scalar(s)[..1] });
    let named = |t: Handle<naga::Type>| match (&module.types[t].name, &module.types[t].inner) {
        (Some(n), _) => n.clone(),
        (None, Ti::Scalar(s)) => scalar(*s).to_owned(),
        (None, Ti::Vector { size, scalar: s }) => vector(*size, *s),
        _ => "another type".to_owned(),
    };
    let name = |t: &Ti| match t {
        Ti::Scalar(s) | Ti::ValuePointer { size: None, scalar: s, .. } => scalar(*s).to_owned(),
        Ti::Vector { size, scalar: s } | Ti::ValuePointer { size: Some(size), scalar: s, .. } => vector(*size, *s),
        Ti::Matrix { columns, rows, .. } => format!("mat{}x{}f", *columns as u8, *rows as u8),
        Ti::Pointer { base, .. } => named(*base),
        t => module.types.iter().find(|(_, ty)| ty.inner == *t).map_or("another type".to_owned(), |(h, _)| named(h)),
    };
    let of = |x: Handle<Expression>| {
        let mut types = naga::front::Typifier::new();
        let around = naga::proc::ResolveContext::with_locals(module, &f.local_variables, &f.arguments);
        types.grow(x, &f.expressions, &around).ok()?;
        Some(name(types.get(x, &module.types)))
    };
    Some(match source {
        FunctionError::InvalidStoreTypes { pointer, value } => format!("A {} is needed here, and this is a {}.", of(*pointer)?, of(*value)?),
        FunctionError::InvalidReturnType { expression: Some(x), expected_ty: Some(t) } => format!("This gives back a {}, and the function says {}.", of(*x)?, named(*t)),
        FunctionError::InvalidIfType(x) => format!("A condition is true or false, and this is a {}.", of(*x)?),
        FunctionError::InvalidCall { error: CallError::ArgumentType { index, required, seen_expression }, .. } => {
            format!("Value {} here should be a {}, and it's a {}.", index + 1, named(*required), of(*seen_expression)?)
        }
        FunctionError::Expression { source: ExpressionError::InvalidBinaryOperandTypes { lhs_type, rhs_type, .. }, .. } => {
            format!("A {} and a {} don't go together here.", name(lhs_type), name(rhs_type))
        }
        _ => return None,
    })
}

/// Whether `something.alpha` is given a value other than 1.
fn writes_alpha(tokens: &[Token]) -> bool {
    tokens.windows(5).any(|w| {
        w[0].text == "."
            && w[1].text == "alpha"
            && match (w[2].text, w[3].text) {
                ("=", "=") => false,
                ("=", v) => !(matches!(v, "1" | "1.0" | "1f" | "1.0f") && w[4].text == ";"),
                ("*" | "+" | "-" | "/", "=") => true,
                _ => false,
            }
    })
}

/// Brackets, sizes and the words a game's shader has no use for.
fn shape(src: &str, tokens: &[Token]) -> Result<(), Mistake> {
    let mut open: Vec<&Token> = Vec::new();
    let mut operators = 0;
    for (i, t) in tokens.iter().enumerate() {
        match t.text {
            "(" | "[" | "{" => {
                open.push(t);
                if open.len() > mech::SHADER_NESTING {
                    return Err(at_token(src, t, "Too many brackets inside each other here. Split this into smaller functions."));
                }
            }
            ")" | "]" | "}" => {
                let pair = match t.text {
                    ")" => "(",
                    "]" => "[",
                    _ => "{",
                };
                match open.pop() {
                    None => return Err(at_token(src, t, format!("This {} closes nothing.", t.text))),
                    Some(o) if o.text != pair => {
                        return Err(at_token(src, o, format!("This {} is never closed: a {} comes first, on line {}.", o.text, t.text, text::place(src, t.at).0)))
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        match t.text {
            ";" | "{" | "}" => operators = 0,
            "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "!" | "~" | "<" | ">" | "=" | "." | "[" => {
                operators += 1;
                if operators > mech::SHADER_STATEMENT_OPERATORS {
                    return Err(at_token(src, t, "This statement is too long. Split it into several."));
                }
            }
            "@" => {
                let what = tokens.get(i + 1).filter(|t| t.kind == Kind::Word).map_or("", |t| t.text);
                if what.is_empty() {
                    return Err(at_token(src, t, "This @ doesn't belong here."));
                }
                // (these only change how the code is compiled)
                if !matches!(what, "must_use" | "diagnostic" | "const") {
                    return Err(at_token(src, t, format!("@{what} isn't needed: the engine sets the shader up. Write fn surface, fn vertex or fn screen, and use attributes for values.")));
                }
            }
            "enable" | "requires" | "diagnostic" if open.is_empty() => {
                return Err(at_token(src, t, format!("{} can't be used here: take this line out.", t.text)))
            }
            "override" if open.is_empty() => return Err(at_token(src, t, "Use const here, or an attribute for a value that changes.")),
            _ => {}
        }
    }
    match open.last() {
        Some(o) => Err(at_token(src, o, format!("This {} is never closed.", o.text))),
        None => Ok(()),
    }
}

/// The parser's words, plainer.
fn say(message: &str, label: &str, word: &str, params: &[Param]) -> String {
    let quoted = |s: &str| s.split('`').nth(1).unwrap_or("").to_owned();
    if message.starts_with("no definition in scope for identifier") {
        let name = quoted(message);
        if name == "in" {
            return "There's no in here: only surface, vertex and screen get it. Pass what you need to this function.".into();
        }
        return match near(&name, helpers()) {
            Some(n) => format!("{name} isn't anything this code knows. Did you mean {n}?"),
            None => format!("{name} isn't anything this code knows."),
        };
    }
    if message.starts_with("invalid field accessor") {
        let name = quoted(message);
        let ours: Vec<String> = usable(params).map(|p| p.name.clone()).collect();
        let members = ["uv", "studs", "position", "world_position", "size", "normal", "view", "distance", "screen_uv", "color", "alpha", "roughness", "metalness", "emission", "pixel"];
        if let Some(n) = near(&name, ours.iter().map(String::as_str)) {
            return format!("There's no {name} here. Did you mean {n}?");
        }
        if let Some(n) = near(&name, members.into_iter()) {
            return format!("There's no {name} here. Did you mean {n}?");
        }
        return format!("There's no {name} here. For params.{name}, add an attribute called {name} to the shader.");
    }
    if message.starts_with("redefinition of") {
        let name = quoted(message);
        return if helpers().any(|h| h == name) {
            format!("{name} is one the engine already has. Give yours another name.")
        } else {
            format!("There are two things called {name}.")
        };
    }
    if message.contains("is recursive") || message.contains("cyclic") || message.contains("recursi") {
        return "This calls itself, which a shader can't do. Use a loop.".into();
    }
    let mut out = message.trim().trim_end_matches('.').to_owned();
    // (what the parser says about the place, when it adds something)
    if !label.is_empty() && !out.contains(label) && label.len() < 90 && !label.starts_with("expected") {
        out = format!("{out} ({label})");
    } else if out == "expected global item" || out.is_empty() {
        out = format!("{word} doesn't belong here");
    }
    let out = out.replace(['`', '"'], "").replace("abstract-float", "number").replace("abstract-int", "whole number");
    let mut letters = out.chars();
    match letters.next() {
        Some(c) => format!("{}{}.", c.to_uppercase(), letters.as_str()),
        None => "Something is wrong here.".into(),
    }
}

/// The names of the prelude and what the engine adds.
pub fn helpers() -> impl Iterator<Item = &'static str> {
    static NAMES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let mut names = vec!["params"];
        for src in [PRELUDE, STAND_INS] {
            names.extend(text::top_names(&text::tokens(src).unwrap_or_default()).iter().map(|t| t.text));
        }
        names
    });
    names.iter().copied()
}

/// The name in `all` a slip away from `name`.
fn near<'a>(name: &str, all: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    // Letters to add, take out, change or swap with their neighbour.
    let slips = |a: &str, b: &str| {
        let (a, b): (Vec<char>, Vec<char>) = (a.to_lowercase().chars().collect(), b.to_lowercase().chars().collect());
        let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
        for i in 0..=a.len() {
            for j in 0..=b.len() {
                d[i][j] = if i == 0 || j == 0 {
                    i + j
                } else {
                    let change = d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
                    let least = change.min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
                    if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] { least.min(d[i - 2][j - 2] + 1) } else { least }
                };
            }
        }
        d[a.len()][b.len()]
    };
    if name.len() > 40 {
        return None;
    }
    all.map(|n| (slips(name, n), n)).filter(|&(d, n)| d <= (n.len() / 3).clamp(1, 2)).min_by_key(|&(d, _)| d).map(|(_, n)| n)
}

/// Bytes range of a span when it lies in the game's own code.
type Here<'a> = &'a dyn Fn(Span) -> Option<(usize, usize)>;

/// The parsed code, looked through for what the engine has to know.
struct Look<'a> {
    src: &'a str,
    module: &'a Module,
    here: Here<'a>,
}

impl Look<'_> {
    fn named(&self, name: &str) -> Option<(Handle<Function>, &Function)> {
        self.module.functions.iter().find(|(h, f)| f.name.as_deref() == Some(name) && (self.here)(self.module.functions.get_span(*h)).is_some())
    }

    fn at(&self, s: Span, message: impl Into<String>) -> Mistake {
        let (from, to) = (self.here)(s).unwrap_or((0, 0));
        // (a function's span is all of it: point at its first line)
        let to = self.src[from..to].find('\n').map_or(to, |n| from + n);
        mistake(self.src, from, to, message)
    }

    /// Whether the function takes `input` and gives `output`.
    fn fits(&self, f: &Function, input: &str, output: &str) -> bool {
        let ty = |h: Handle<naga::Type>| &self.module.types[h];
        let vector = |n: naga::VectorSize| naga::TypeInner::Vector { size: n, scalar: naga::Scalar::F32 };
        f.arguments.len() == 1
            && ty(f.arguments[0].ty).name.as_deref() == Some(input)
            && f.result.as_ref().is_some_and(|r| match output {
                "vec3f" => ty(r.ty).inner == vector(naga::VectorSize::Tri),
                "vec4f" => ty(r.ty).inner == vector(naga::VectorSize::Quad),
                name => ty(r.ty).name.as_deref() == Some(name),
            })
    }

    fn functions(&self) -> Result<Checked, Mistake> {
        for (h, g) in self.module.global_variables.iter() {
            let span = self.module.global_variables.get_span(h);
            if (self.here)(span).is_some() && g.space != naga::AddressSpace::Private {
                return Err(self.at(span, "Only var<private>, const and attributes can hold values here."));
            }
        }
        let mut found = Checked::default();
        for (name, input, output) in [("surface", "SurfaceInput", "Surface"), ("vertex", "VertexInput", "vec3f"), ("screen", "ScreenInput", "vec4f")] {
            let Some((h, f)) = self.named(name) else { continue };
            if !self.fits(f, input, output) {
                return Err(self.at(self.module.functions.get_span(h), format!("Write this as fn {name}(in: {input}) -> {output}.")));
            }
            let mut uses = Uses::default();
            self.walk(h, None, &mut HashSet::new(), &mut uses)?;
            // What this function can't use, with where it does.
            let wrong = |called: &str| uses.calls.iter().find(|(n, _)| n == called).map(|&(_, s)| s);
            let refuse: &[(&str, &str)] = match name {
                "vertex" => &[
                    ("sunlight", "sunlight only works in surface."),
                    ("scene_color", "scene_color only works in screen."),
                    ("scene_distance", "scene_distance only works in screen."),
                    ("scene_position", "scene_position only works in screen."),
                    ("texture1", "Use texture1_level(uv, 0.0) in vertex."),
                    ("texture2", "Use texture2_level(uv, 0.0) in vertex."),
                    ("texture3", "Use texture3_level(uv, 0.0) in vertex."),
                    ("texture4", "Use texture4_level(uv, 0.0) in vertex."),
                ],
                "surface" => &[
                    ("scene_color", "scene_color only works in screen."),
                    ("scene_distance", "scene_distance only works in screen."),
                    ("scene_position", "scene_position only works in screen."),
                ],
                _ => &[("sunlight", "sunlight only works in surface.")],
            };
            if let Some((span, why)) = refuse.iter().find_map(|(n, why)| wrong(n).map(|s| (s, *why))) {
                return Err(self.at(span, why));
            }
            match name {
                "surface" => {
                    found.surface = true;
                    found.discards = uses.kill.is_some();
                    found.blends = uses.clear_surface;
                }
                "vertex" => {
                    found.vertex = true;
                    if let Some(s) = uses.kill {
                        return Err(self.at(s, "discard only works in surface and screen."));
                    }
                    if let Some(s) = uses.slope {
                        return Err(self.at(s, "dpdx, dpdy and fwidth only work in surface and screen."));
                    }
                }
                _ => found.screen = true,
            }
        }
        if !(found.surface || found.vertex || found.screen) {
            return Err(match ["surface", "vertex", "screen", "fragment", "main"].into_iter().find_map(|n| self.named(n)) {
                Some((h, _)) => self.at(self.module.functions.get_span(h), HOW_TO_START),
                None => whole(self.src, HOW_TO_START),
            });
        }
        // (a function nothing calls yet can still hold an endless loop, and is compiled)
        for (h, _) in self.module.functions.iter() {
            self.walk(h, None, &mut HashSet::new(), &mut Uses::default())?;
        }
        Ok(found)
    }

    /// Everything function `f` does, with what it calls. `from` is where the
    /// game's own code called into a helper.
    fn walk(&self, f: Handle<Function>, from: Option<Span>, seen: &mut HashSet<Handle<Function>>, uses: &mut Uses) -> Result<(), Mistake> {
        if !seen.insert(f) {
            return Ok(());
        }
        let func = &self.module.functions[f];
        for (h, e) in func.expressions.iter() {
            let span = from.unwrap_or_else(|| func.expressions.get_span(h));
            match e {
                Expression::Derivative { .. } => uses.slope = uses.slope.or(Some(span)),
                Expression::Compose { ty, components } if from.is_none() && self.module.types[*ty].name.as_deref() == Some("Surface") => {
                    let one = components.last().is_some_and(|a| {
                        matches!(func.expressions[*a], Expression::Literal(naga::Literal::F32(n)) if n >= 1.0)
                    });
                    uses.clear_surface |= !one;
                }
                _ => {}
            }
        }
        self.block(func, &func.body, from, seen, uses)
    }

    fn block(&self, func: &Function, block: &naga::Block, from: Option<Span>, seen: &mut HashSet<Handle<Function>>, uses: &mut Uses) -> Result<(), Mistake> {
        for (s, span) in block.span_iter() {
            let span = from.unwrap_or(*span);
            match s {
                Statement::Kill => uses.kill = uses.kill.or(Some(span)),
                Statement::Block(b) => self.block(func, b, from, seen, uses)?,
                Statement::If { accept, reject, .. } => {
                    self.block(func, accept, from, seen, uses)?;
                    self.block(func, reject, from, seen, uses)?;
                }
                Statement::Switch { cases, .. } => {
                    for c in cases {
                        self.block(func, &c.body, from, seen, uses)?;
                    }
                }
                Statement::Loop { body, continuing, break_if } => {
                    let last = break_if.is_some_and(|b| constant(func, b) != Some(false));
                    if !last && !ends(func, body, true) {
                        return Err(self.at(span, "This loop never ends. Give it a break, or a condition that stops it."));
                    }
                    self.block(func, body, from, seen, uses)?;
                    self.block(func, continuing, from, seen, uses)?;
                }
                Statement::Call { function, .. } => {
                    let name = self.module.functions[*function].name.clone().unwrap_or_default();
                    let own = (self.here)(self.module.functions.get_span(*function)).is_some();
                    if !own {
                        uses.calls.push((name, span));
                    }
                    self.walk(*function, if own { from } else { Some(span) }, seen, uses)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The code's own variables fit in what a graphics card gives one pixel.
    fn memory(&self) -> Result<(), Mistake> {
        let mut sizes = naga::proc::Layouter::default();
        // (what it refuses, the validator says better)
        if sizes.update(self.module.to_ctx()).is_err() {
            return Ok(());
        }
        let size = |t: Handle<naga::Type>| sizes[t].size;
        let most = mech::SHADER_MEMORY;
        let too_big = || format!("This keeps too much in variables: {} KB is the most.", most / 1024);
        let mut total = 0u32;
        for (h, c) in self.module.constants.iter() {
            if size(c.ty) > most {
                return Err(self.at(self.module.constants.get_span(h), too_big()));
            }
        }
        for (h, g) in self.module.global_variables.iter() {
            total = total.saturating_add(size(g.ty));
            if total > most {
                return Err(self.at(self.module.global_variables.get_span(h), too_big()));
            }
        }
        for (_, f) in self.module.functions.iter() {
            for (h, l) in f.local_variables.iter() {
                total = total.saturating_add(size(l.ty));
                if total > most {
                    return Err(self.at(f.local_variables.get_span(h), too_big()));
                }
            }
            for (h, e) in f.expressions.iter() {
                if let Expression::Compose { ty, .. } | Expression::ZeroValue(ty) = e {
                    if size(*ty) > most {
                        return Err(self.at(f.expressions.get_span(h), too_big()));
                    }
                }
            }
        }
        Ok(())
    }

    /// How much there is to compile once every call is written out, which is
    /// what drivers do. Gives back the steps of one turn of the heaviest loop,
    /// without the loops in it.
    fn steps(&self) -> Result<u32, Mistake> {
        #[derive(Clone, Copy, Default)]
        struct Cost {
            all: u64,
            /// Without its loops.
            plain: u64,
        }
        struct Count<'a> {
            of: &'a HashMap<Handle<Function>, Cost>,
            heaviest: &'a mut u64,
        }
        impl Count<'_> {
            fn block(&mut self, b: &naga::Block) -> Cost {
                let mut sum = Cost::default();
                for s in b.iter() {
                    let c = match s {
                        Statement::Emit(range) => {
                            let n = range.clone().count() as u64;
                            Cost { all: n, plain: n }
                        }
                        Statement::Call { function, .. } => self.of.get(function).copied().unwrap_or_default(),
                        Statement::Block(b) => self.block(b),
                        Statement::If { accept, reject, .. } => add(self.block(accept), self.block(reject)),
                        Statement::Switch { cases, .. } => cases.iter().map(|c| self.block(&c.body)).fold(Cost::default(), add),
                        Statement::Loop { body, continuing, .. } => {
                            let turn = add(self.block(body), self.block(continuing));
                            *self.heaviest = turn.plain.max(*self.heaviest);
                            Cost { all: turn.all, plain: 0 }
                        }
                        _ => Cost::default(),
                    };
                    sum = add(add(sum, c), Cost { all: 1, plain: 1 });
                }
                sum
            }
        }
        fn add(a: Cost, b: Cost) -> Cost {
            Cost { all: a.all.saturating_add(b.all), plain: a.plain.saturating_add(b.plain) }
        }
        // (a function only calls those before it in the arena)
        let mut of = HashMap::new();
        let mut heaviest = 0;
        for (h, f) in self.module.functions.iter() {
            let mut cost = Count { of: &of, heaviest: &mut heaviest }.block(&f.body);
            // What the engine's own reads take is more than the stand-ins say.
            if (self.here)(self.module.functions.get_span(h)).is_none() {
                cost.plain += match f.name.as_deref().unwrap_or("") {
                    "sunlight" => 200,
                    n if n.starts_with("texture") || n.starts_with("scene_") => 20,
                    _ => 0,
                };
            }
            if cost.all > mech::SHADER_STEPS {
                return Err(self.at(self.module.functions.get_span(h), "This function is too much work once everything it calls is counted. Call less, or use a loop."));
            }
            of.insert(h, cost);
        }
        Ok(heaviest.min(u32::MAX as u64) as u32)
    }
}

#[derive(Default)]
struct Uses {
    kill: Option<Span>,
    /// dpdx and the like.
    slope: Option<Span>,
    /// Makes a Surface whose alpha isn't plainly 1.
    clear_surface: bool,
    /// The engine's helpers it calls, and where.
    calls: Vec<(String, Span)>,
}

fn constant(f: &Function, e: Handle<Expression>) -> Option<bool> {
    match f.expressions[e] {
        Expression::Literal(naga::Literal::Bool(b)) => Some(b),
        _ => None,
    }
}

/// Whether a loop's body can leave the loop. `own`: a break here is the loop's.
fn ends(f: &Function, block: &naga::Block, own: bool) -> bool {
    block.iter().any(|s| match s {
        Statement::Break => own,
        Statement::Return { .. } | Statement::Kill => true,
        Statement::Block(b) => ends(f, b, own),
        Statement::If { condition, accept, reject } => match constant(f, *condition) {
            Some(true) => ends(f, accept, own),
            Some(false) => ends(f, reject, own),
            None => ends(f, accept, own) || ends(f, reject, own),
        },
        Statement::Switch { cases, .. } => cases.iter().any(|c| ends(f, &c.body, false)),
        Statement::Loop { body, .. } => ends(f, body, false),
        _ => false,
    })
}

/// The kind of parameter a line of `Params` is, for loading it from the
/// uniform's vec4 number `k`.
pub fn load(p: &Param, k: usize) -> String {
    let from = format!("rg_data.params[{k}]");
    let value = match p.kind {
        ParamKind::Number => format!("{from}.x"),
        ParamKind::Bool => format!("{from}.x > 0.5"),
        ParamKind::Vector2 => format!("{from}.xy"),
        ParamKind::Vector3 | ParamKind::Color => format!("{from}.xyz"),
    };
    format!("    params.{} = {value};\n", p.name)
}

pub fn prelude() -> &'static str {
    PRELUDE
}

#[cfg(test)]
mod tests;
