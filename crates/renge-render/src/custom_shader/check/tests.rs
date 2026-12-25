use super::*;
use renge_core::shader_class::TEMPLATES;

fn part(body: &str) -> String {
    format!("fn surface(in: SurfaceInput) -> Surface {{\n    var s = part_surface(in);\n{body}\n    return s;\n}}\n")
}

/// The mistake in `src`, as `line:column message`.
fn wrong(src: &str) -> String {
    match check(src, &[]) {
        Ok(c) => panic!("passed: {c:?}\n{src}"),
        Err(m) => format!("{}:{} {}", m.line, m.column, m.message),
    }
}

#[test]
fn every_template_passes() {
    for t in TEMPLATES {
        let c = check(t.source, &t.params()).unwrap_or_else(|m| panic!("{}: {m}", t.name));
        assert_eq!(c.screen, t.screen, "{}", t.name);
        assert_eq!(c.surface, !t.screen, "{}", t.name);
    }
    let of = |name: &str| {
        let t = TEMPLATES.iter().find(|t| t.name == name).unwrap();
        check(t.source, &t.params()).unwrap()
    };
    assert!(of("Hologram").blends && of("Hologram").uses_time && !of("Hologram").discards);
    assert!(of("Water ripples").vertex && !of("Water ripples").blends);
    assert!(of("Dissolve").discards && !of("Dissolve").blends);
    assert!(!of("Toon").uses_time && !of("Toon").blends);
    assert!(of("Outline").uses_distance && !of("Pixelate").uses_distance);
}

#[test]
fn a_mistake_is_told_with_its_own_line_and_column() {
    assert_eq!(wrong(&part("    s.color = vec3f(1.0)")), "4:5 Expected ;, found return.");
    assert_eq!(wrong(&part("    s.color = nosie(in.uv) * in.color;")), "3:15 nosie isn't anything this code knows. Did you mean noise?");
    assert!(wrong(&part("    s.color = params.Speed * in.color;")).starts_with("3:22 There's no Speed here. For params.Speed, add an attribute called Speed"));
    assert!(wrong(&part("    s.colour = in.color;")).ends_with("Did you mean color?"));
    assert_eq!(wrong(&part("    s.color = 1.0;")), "3:15 A vec3f is needed here, and this is a f32.");
    assert_eq!(wrong(&part("    s.color = in.color * in.uv;")), "3:15 A vec3f and a vec2f don't go together here.");
    assert_eq!(wrong(&part("    s.alpha = noise(in.color);")), "3:21 Value 1 here should be a vec2f, and it's a vec3f.");
    assert_eq!(wrong("fn surface(in: SurfaceInput) -> Surface {\n    return in.color;\n}"), "2:12 This gives back a vec3f, and the function says Surface.");
    assert_eq!(wrong("fn surface(in: SurfaceInput) -> Surface {\n    return part_surface(in);\n"), "1:41 This { is never closed.");
    assert!(wrong("fn a() -> f32 { return 1.0; }").contains("nothing to draw yet"));
    assert_eq!(wrong("fn surface() -> Surface { return Surface(); }"), "1:1 Write this as fn surface(in: SurfaceInput) -> Surface.");
    assert_eq!(wrong("fn screen(in: ScreenInput) -> vec3f { return in.color.rgb; }"), "1:1 Write this as fn screen(in: ScreenInput) -> vec4f.");
    assert!(wrong("fn noise(p: vec2f) -> f32 { return 1.0; }\nfn surface(in: SurfaceInput) -> Surface { return part_surface(in); }").contains("another name"));
    assert!(wrong("@fragment\nfn main() -> @location(0) vec4f { return vec4f(1.0); }").starts_with("1:1 @fragment isn't needed"));
}

#[test]
fn names_near_an_attribute_are_suggested() {
    let params = TEMPLATES[1].params();
    let m = check(&part("    s.color = params.Colour;"), &params).unwrap_err();
    assert_eq!(m.message, "There's no Colour here. Did you mean Color?");
}

#[test]
fn what_only_works_elsewhere_says_so() {
    let vertex = |body: &str| format!("fn vertex(in: VertexInput) -> vec3f {{\n    {body}\n}}");
    assert!(wrong(&vertex("return in.position + texture1(in.uv).rgb;")).starts_with("2:26 Use texture1_level(uv, 0.0)"));
    assert!(wrong(&vertex("return in.position * sunlight(in.position);")).contains("sunlight only works in surface"));
    assert!(wrong(&vertex("return in.position * fwidth(in.uv.x);")).contains("fwidth only work in surface"));
    assert!(wrong(&vertex("if (in.uv.x > 0.5) { discard; } return in.position;")).contains("discard only works"));
    assert!(wrong(&part("    s.color = scene_color(in.uv).rgb;")).starts_with("3:15 scene_color only works in screen"));
    let ok = check(&vertex("return in.position + texture2_level(in.uv, 0.0).rgb;"), &[]).unwrap();
    assert!(ok.vertex && !ok.surface && ok.textures == 2);
}

#[test]
fn loops_that_never_end_are_refused() {
    for l in ["loop { x += 1.0; }", "while (true) { x += 1.0; }", "for (;;) { x += 1.0; }", "loop { switch (1) { default: { break; } } }", "loop { loop { break; } }"] {
        assert!(wrong(&part(&format!("    var x = 0.0;\n    {l}\n    s.color.r = x;"))).starts_with("4:5 This loop never ends"), "{l}");
    }
    for l in ["loop { x += 1.0; if (x > 9.0) { break; } }", "while (x < 9.0) { x += 1.0; }", "for (var i = 0; i < 9; i++) { x += 1.0; }", "loop { return s; }", "loop { x += 1.0; continuing { break if x > 5.0; } }"] {
        check(&part(&format!("    var x = 0.0;\n    {l}\n    s.color.r = x;")), &[]).unwrap_or_else(|m| panic!("{l}: {m}"));
    }
}

#[test]
fn work_and_memory_have_a_limit() {
    let mut src = String::from("fn work0(x: f32) -> f32 { return sin(x); }\n");
    for i in 1..40 {
        src += &format!("fn work{i}(x: f32) -> f32 {{ return work{0}(x) + work{0}(x + 1.0); }}\n", i - 1);
    }
    src += &part("    s.color.r = work39(in.uv.x);");
    assert!(wrong(&src).contains("too much work"));
    assert!(wrong(&part("    var big: array<vec4f, 5000>;\n    s.color.r = big[i32(in.uv.x)].x;")).contains("too much in variables"));
    assert!(wrong(&format!("var<private> big: array<f32, 1000000>;\n{}", part("    s.color.r = big[i32(in.uv.x)];"))).contains("too much in variables"));
    assert!(wrong(&"x".repeat(mech::SHADER_SOURCE_MAX + 1)).contains("too long"));
}

#[test]
fn rubbish_is_refused_and_never_panics() {
    let long = |a: &str, n: usize, b: &str| format!("{a}{}", b.repeat(n));
    let mut all = vec![
        String::new(),
        "   \n\n".into(),
        "// only a comment".into(),
        "/* open".into(),
        "\0\0\u{1}\u{2}PNG\u{7f}éIHDR".into(),
        "print('hello from Luau')".into(),
        "void main() { gl_FragColor = vec4(1.0); }".into(),
        "enable f16;".into(),
        "@group(0) @binding(0) var<uniform> x: f32;".into(),
        "var t: texture_2d<f32>;".into(),
        "var<storage> t: array<f32>;".into(),
        "}}}}".into(),
        "é".into(),
        "fn surface(in: SurfaceInput) -> Surface { return surface(in); }".into(),
        "const A = 1 / 0;".into(),
        "const A = array<f32, 4000000000>();".into(),
        "struct surface { a: f32 }".into(),
        "fn surface(in: Surface".into(),
        "alias Surface = f32;".into(),
        long("", 5000, "("),
        long("const a = ", 20000, "-"),
        long("const a = 1", 20000, "+1"),
        long("const a = ", 5000, "vec3("),
        long("", 9000, "fn "),
        part(&format!("    s.color.r = in.uv.x{};", " + in.uv.x".repeat(5000))),
        part(&"if (in.uv.x > 0.5) {".repeat(3000)),
    ];
    // Every template cut off anywhere, and with a letter changed.
    for t in TEMPLATES {
        for k in (0..t.source.len()).step_by(37).filter(|k| t.source.is_char_boundary(*k)) {
            all.push(t.source[..k].to_owned());
            all.push(format!("{}#{}", &t.source[..k], &t.source[k..]));
        }
    }
    for src in all {
        if let Err(m) = check(&src, &TEMPLATES[1].params()) {
            assert!(m.line >= 1 && m.column >= 1 && m.from <= m.to && m.to <= src.len(), "{m:?}");
            assert!(src.is_char_boundary(m.from) && src.is_char_boundary(m.to));
            assert!(m.line as usize <= src.lines().count().max(1), "{m:?} in {} lines", src.lines().count());
            assert!(m.message.ends_with(['.', '?']), "{m:?}");
        }
    }
}

#[test]
fn a_heavy_loop_gets_fewer_turns() {
    let turns = |body: &str| check(&part(body), &[]).unwrap().turns();
    let most = renge_core::mech::SHADER_LOOP_TURNS;
    assert_eq!(turns(""), most);
    assert_eq!(turns("for (var i = 0; i < 50; i++) { s.color.x += 0.01; }"), most);
    // A hundred steps through a cloud still fit.
    let cloud = turns("for (var i = 0; i < 100; i++) { s.color.x += fbm3(in.world_position + f32(i)); }");
    assert!((100..most).contains(&cloud), "{cloud}");
    let inner = turns("for (var i = 0; i < 9; i++) { for (var j = 0; j < 9; j++) { s.color.x += fbm3(in.world_position + f32(i * j)); } }");
    assert!(inner <= cloud && inner > cloud / 2, "{inner} {cloud}");
    let heavy = "s.color += vec3f(fbm3(s.color));".repeat(30);
    let heavy = turns(&format!("for (var i = 0; i < 2000; i++) {{ {heavy} }}"));
    assert!((1..60).contains(&heavy), "{heavy}");
}
