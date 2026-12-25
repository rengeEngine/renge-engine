//! The Shader class: code a game brings to draw its own parts and screen.
//! What it does depends on where it is: in a part it draws that part, in a
//! MaterialVariant every part with that variant, in Lighting or the Camera
//! the finished picture. The code is checked and run by
//! crates/renge-render/src/custom_shader.rs; docs/SHADERS.md is the manual.

use rbx_dom_weak::types::{Attributes, Color3, Ref, Variant};
use rbx_dom_weak::ustr;

use crate::doc::Document;

pub const CLASS: &str = "Shader";
/// The pictures a shader can read (`texture1` … `texture4` in its code).
pub const TEXTURES: [&str; 4] = ["Texture1", "Texture2", "Texture3", "Texture4"];

/// The class for the reflection database (doc.rs `db`), which doesn't have it.
pub(crate) fn descriptor() -> rbx_reflection::ClassDescriptor<'static> {
    use rbx_reflection::{ClassDescriptor, DataType, PropertyDescriptor, Scriptability};
    let mut class = ClassDescriptor::new(CLASS);
    class.superclass = Some("Instance");
    let text = || Variant::ContentId(String::new().into());
    let mut add = |name: &'static str, default: Variant| {
        let mut property = PropertyDescriptor::new(name, DataType::Value(default.ty()));
        property.scriptability = Scriptability::ReadWrite;
        class.properties.insert(name, property);
        class.default_properties.insert(name, default);
    };
    add("Enabled", Variant::Bool(true));
    add("Source", Variant::String(String::new()));
    for name in TEXTURES {
        add(name, text());
    }
    class
}

/// What an attribute is in the code (`params.Name`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamKind {
    Number,
    Bool,
    Vector2,
    Vector3,
    Color,
}

impl ParamKind {
    pub fn wgsl(self) -> &'static str {
        match self {
            ParamKind::Number => "f32",
            ParamKind::Bool => "bool",
            ParamKind::Vector2 => "vec2<f32>",
            ParamKind::Vector3 | ParamKind::Color => "vec3<f32>",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub kind: ParamKind,
    pub value: [f32; 4],
}

/// One attribute as a parameter; None for the kinds code can't take.
fn param(name: &str, v: &Variant) -> Option<Param> {
    // (a name the language can spell: letters, digits and _, not starting with a digit or _)
    let mut chars = name.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let (kind, value) = match v {
        Variant::Float64(n) => (ParamKind::Number, [*n as f32, 0.0, 0.0, 0.0]),
        Variant::Float32(n) => (ParamKind::Number, [*n, 0.0, 0.0, 0.0]),
        Variant::Int32(n) => (ParamKind::Number, [*n as f32, 0.0, 0.0, 0.0]),
        Variant::Int64(n) => (ParamKind::Number, [*n as f32, 0.0, 0.0, 0.0]),
        Variant::Bool(b) => (ParamKind::Bool, [f32::from(u8::from(*b)), 0.0, 0.0, 0.0]),
        Variant::Vector2(v) => (ParamKind::Vector2, [v.x, v.y, 0.0, 0.0]),
        Variant::Vector3(v) => (ParamKind::Vector3, [v.x, v.y, v.z, 0.0]),
        Variant::Color3(c) => (ParamKind::Color, [c.r, c.g, c.b, 0.0]),
        Variant::Color3uint8(c) => (ParamKind::Color, bytes([c.r, c.g, c.b])),
        Variant::BrickColor(b) => {
            let c = b.to_color3uint8();
            (ParamKind::Color, bytes([c.r, c.g, c.b]))
        }
        _ => return None,
    };
    Some(Param { name: name.to_owned(), kind, value: value.map(|n| if n.is_finite() { n } else { 0.0 }) })
}

fn bytes([r, g, b]: [u8; 3]) -> [f32; 4] {
    [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, 0.0]
}

/// A shader's attributes as its parameters, by name; the first
/// `mech::SHADER_PARAMS` of them.
pub fn params(doc: &Document, r: Ref) -> Vec<Param> {
    let Some(Variant::Attributes(a)) = doc.dom.get_by_ref(r).and_then(|i| i.properties.get(&ustr("Attributes"))) else {
        return Vec::new();
    };
    a.iter().filter_map(|(name, v)| param(name, v)).take(crate::mech::SHADER_PARAMS).collect()
}

pub fn enabled(doc: &Document, r: Ref) -> bool {
    !matches!(doc.dom.get_by_ref(r).and_then(|i| i.properties.get(&ustr("Enabled"))), Some(Variant::Bool(false)))
}

/// The code, as text ("" for a value that isn't).
pub fn source(doc: &Document, r: Ref) -> String {
    match doc.dom.get_by_ref(r).and_then(|i| i.properties.get(&ustr("Source"))) {
        Some(Variant::String(s)) => s.clone(),
        Some(Variant::BinaryString(b)) => String::from_utf8_lossy(b.as_ref()).into_owned(),
        _ => String::new(),
    }
}

/// The address of picture `k` (0..4); None when it has none.
pub fn texture(doc: &Document, r: Ref, k: usize) -> Option<String> {
    let uri = match doc.dom.get_by_ref(r)?.properties.get(&ustr(TEXTURES[k]))? {
        Variant::ContentId(c) => c.as_str().to_owned(),
        Variant::Content(c) => c.as_uri()?.to_owned(),
        Variant::String(s) => s.clone(),
        _ => return None,
    };
    let uri = uri.trim();
    (!uri.is_empty()).then(|| uri.to_owned())
}

/// The first Shader directly in `parent` that is on.
pub fn child_shader(doc: &Document, parent: Ref) -> Option<Ref> {
    doc.dom
        .get_by_ref(parent)?
        .children()
        .iter()
        .copied()
        .find(|c| doc.dom.get_by_ref(*c).is_some_and(|i| i.class == CLASS) && enabled(doc, *c))
}

/// A shader to start from (Insert > Shader).
pub struct Template {
    pub name: &'static str,
    /// One line for the menu's tooltip.
    pub about: &'static str,
    pub source: &'static str,
    /// Draws the whole picture (goes in Lighting) rather than a part.
    pub screen: bool,
    attributes: &'static [(&'static str, Value)],
}

enum Value {
    N(f64),
    B(bool),
    C(u8, u8, u8),
}
use Value::{B, C, N};

pub static TEMPLATES: &[Template] = &[
    Template {
        name: "New part shader",
        about: "A few lines to start from: the part's own look with a color that comes and goes",
        source: include_str!("shader_templates/blank_part.wgsl"),
        screen: false,
        attributes: &[("Color", C(255, 120, 60))],
    },
    Template {
        name: "Hologram",
        about: "See-through glowing stripes that drift upwards",
        source: include_str!("shader_templates/hologram.wgsl"),
        screen: false,
        attributes: &[("Color", C(60, 200, 255)), ("Speed", N(0.6)), ("Stripes", N(1.5))],
    },
    Template {
        name: "Water ripples",
        about: "Rings that run out from the middle and move the top of the part",
        source: include_str!("shader_templates/water_ripples.wgsl"),
        screen: false,
        attributes: &[("Color", C(40, 130, 190)), ("Height", N(0.6)), ("Rings", N(1.2)), ("Speed", N(3.0))],
    },
    Template {
        name: "Dissolve",
        about: "The part burns away with a glowing edge",
        source: include_str!("shader_templates/dissolve.wgsl"),
        screen: false,
        attributes: &[("Amount", N(0.4)), ("Detail", N(0.8)), ("EdgeColor", C(255, 130, 30)), ("Loop", B(true))],
    },
    Template {
        name: "Toon",
        about: "Flat steps of light, like a cartoon",
        source: include_str!("shader_templates/toon.wgsl"),
        screen: false,
        attributes: &[("Outline", N(0.8)), ("Shade", N(0.35)), ("Steps", N(3.0))],
    },
    Template {
        name: "Scrolling lava",
        about: "A dark crust over glowing cracks that flow",
        source: include_str!("shader_templates/lava.wgsl"),
        screen: false,
        attributes: &[("Color", C(255, 70, 15)), ("FlowX", N(0.12)), ("FlowY", N(0.05)), ("Glow", N(1.3)), ("Scale", N(0.35))],
    },
    Template {
        name: "Force shield",
        about: "See-through hexagons that light up at the edge",
        source: include_str!("shader_templates/force_shield.wgsl"),
        screen: false,
        attributes: &[("Cells", N(14.0)), ("Color", C(90, 170, 255)), ("Speed", N(0.35))],
    },
    Template {
        name: "New screen shader",
        about: "A few lines to start from: the whole picture, tinted",
        source: include_str!("shader_templates/blank_screen.wgsl"),
        screen: true,
        attributes: &[("Tint", C(255, 235, 205))],
    },
    Template {
        name: "Vignette and color grade",
        about: "Darker corners, and the picture's tint, contrast and saturation",
        source: include_str!("shader_templates/vignette.wgsl"),
        screen: true,
        attributes: &[("Contrast", N(1.1)), ("Saturation", N(1.15)), ("Tint", C(255, 246, 230)), ("Vignette", N(0.7))],
    },
    Template {
        name: "Pixelate",
        about: "Big square pixels with fewer colors",
        source: include_str!("shader_templates/pixelate.wgsl"),
        screen: true,
        attributes: &[("Colors", N(16.0)), ("Size", N(6.0))],
    },
    Template {
        name: "CRT",
        about: "An old television: curved glass and scan lines",
        source: include_str!("shader_templates/crt.wgsl"),
        screen: true,
        attributes: &[("Curve", N(0.05)), ("Lines", N(0.22)), ("Shift", N(1.5))],
    },
    Template {
        name: "Outline",
        about: "Lines around everything that stands out",
        source: include_str!("shader_templates/outline.wgsl"),
        screen: true,
        attributes: &[("Color", C(15, 15, 25)), ("Range", N(400.0)), ("Thickness", N(1.5))],
    },
];

impl Template {
    pub fn attributes(&self) -> Attributes {
        let mut a = Attributes::new();
        for (name, v) in self.attributes {
            let v = match v {
                N(n) => Variant::Float64(*n),
                B(b) => Variant::Bool(*b),
                C(r, g, b) => Variant::Color3(Color3::new(f32::from(*r) / 255.0, f32::from(*g) / 255.0, f32::from(*b) / 255.0)),
            };
            a.insert((*name).to_owned(), v);
        }
        a
    }

    /// Its attributes as the code sees them.
    pub fn params(&self) -> Vec<Param> {
        self.attributes().iter().filter_map(|(n, v)| param(n, v)).collect()
    }

    pub fn build(&self) -> rbx_dom_weak::InstanceBuilder {
        rbx_dom_weak::InstanceBuilder::new(CLASS)
            .with_name(self.name)
            .with_property("Source", Variant::String(self.source.to_owned()))
            .with_property("Attributes", Variant::Attributes(self.attributes()))
    }
}

/// What a Shader made without a template holds (Insert Object, a plugin).
pub fn starter(screen: bool) -> &'static Template {
    TEMPLATES.iter().find(|t| t.screen == screen).unwrap_or(&TEMPLATES[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{is_creatable, DocKind, Document};
    use rbx_dom_weak::InstanceBuilder;

    fn place() -> (Document, Ref) {
        let mut d = Document::empty();
        d.ensure_services();
        let ws = d.workspace().unwrap();
        let part = d.dom.insert(ws, InstanceBuilder::new("Part"));
        let s = d.dom.insert(part, TEMPLATES[1].build().with_property("Texture2", Variant::ContentId("renge://pic".into())));
        (d, s)
    }

    #[test]
    fn a_shader_is_a_class_like_any_other() {
        assert!(is_creatable(CLASS));
        assert!(crate::doc::is_a(CLASS, "Instance"));
        let (d, s) = place();
        assert_eq!(d.prop(s, "Enabled"), Some(Variant::Bool(true)));
        assert_eq!(d.prop(s, "Texture1"), Some(Variant::ContentId(String::new().into())));
        let part = d.dom.get_by_ref(s).unwrap().parent();
        assert_eq!(child_shader(&d, part), Some(s));
        assert_eq!(texture(&d, s, 0), None);
        assert_eq!(texture(&d, s, 1).as_deref(), Some("renge://pic"));
    }

    #[test]
    fn it_is_saved_and_read_back_in_both_file_types() {
        let (mut d, s) = place();
        d.dom.get_by_ref_mut(s).unwrap().properties.insert(ustr("Enabled"), Variant::Bool(false));
        let dir = std::env::temp_dir().join(format!("renge-shader-class-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["renge", "rengex"] {
            let path = dir.join(format!("place.{ext}"));
            d.save_to(&path).unwrap();
            let back = Document::open(&path).unwrap();
            assert_eq!(back.kind, DocKind::Place);
            let r = back.dom.descendants().find(|i| i.class == CLASS).expect("the shader").referent();
            assert_eq!(source(&back, r), TEMPLATES[1].source, "{ext}");
            assert!(!enabled(&back, r), "{ext}");
            assert_eq!(texture(&back, r, 1).as_deref(), Some("renge://pic"), "{ext}");
            assert_eq!(params(&back, r), TEMPLATES[1].params(), "{ext}");
        }
        _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn attributes_the_code_can_take_become_parameters() {
        let p = |v| param("Speed", &v).map(|p| (p.kind, p.value));
        assert_eq!(p(Variant::Float64(3.0)), Some((ParamKind::Number, [3.0, 0.0, 0.0, 0.0])));
        assert_eq!(p(Variant::Bool(true)), Some((ParamKind::Bool, [1.0, 0.0, 0.0, 0.0])));
        assert_eq!(p(Variant::Float64(f64::NAN)), Some((ParamKind::Number, [0.0; 4])));
        assert_eq!(p(Variant::String("x".into())), None);
        for name in ["", "2nd", "_x", "my speed", "größe", "a.b"] {
            assert_eq!(param(name, &Variant::Bool(true)), None, "{name}");
        }
    }
    /// Writes examples/shaders.renge again after a template changed:
    /// `cargo test -p renge-core --lib write_the_sample_place -- --ignored`
    #[test]
    #[ignore = "writes a file"]
    fn write_the_sample_place() {
        use rbx_dom_weak::types::{CFrame, Enum, Matrix3, UDim2, Vector2, Vector3};
        let mut d = Document::new_place();
        let root = d.dom.root_ref();
        let ws = d.workspace().unwrap();
        let service = |d: &Document, name: &str| d.find_child(root, name).unwrap();
        let template = |name: &str| TEMPLATES.iter().find(|t| t.name == name).unwrap();
        let part = |name: &str, class: &str, size: [f32; 3], at: [f32; 3], color: [u8; 3]| {
            InstanceBuilder::new(class)
                .with_name(name)
                .with_property("Anchored", true)
                .with_property("Size", Vector3::new(size[0], size[1], size[2]))
                .with_property("CFrame", CFrame::new(Vector3::new(at[0], at[1], at[2]), Matrix3::identity()))
                .with_property("Color", Variant::Color3uint8(rbx_dom_weak::types::Color3uint8::new(color[0], color[1], color[2])))
                .with_property("Material", Enum::from_u32(272))
        };
        let label = |text: &str, up: f32| {
            InstanceBuilder::new("BillboardGui")
                .with_name("Label")
                .with_property("Size", UDim2::new(rbx_dom_weak::types::UDim::new(0.0, 170), rbx_dom_weak::types::UDim::new(0.0, 26)))
                .with_property("StudsOffsetWorldSpace", Vector3::new(0.0, up, 0.0))
                .with_property("MaxDistance", 120.0f32)
                .with_child(
                    InstanceBuilder::new("TextLabel")
                        .with_property("Size", UDim2::new(rbx_dom_weak::types::UDim::new(1.0, 0), rbx_dom_weak::types::UDim::new(1.0, 0)))
                        .with_property("BackgroundTransparency", 0.35f32)
                        .with_property("BackgroundColor3", Color3::new(0.05, 0.05, 0.08))
                        .with_property("TextColor3", Color3::new(1.0, 1.0, 1.0))
                        .with_property("TextSize", 16.0f32)
                        .with_property("Text", text),
                )
        };
        let round = |b: InstanceBuilder| b.with_property("Shape", Enum::from_u32(0));
        let show = [
            ("Hologram", part("Globe", "Part", [7.0, 7.0, 7.0], [-30.0, 5.0, -30.0], [200, 220, 255]), true),
            ("Dissolve", part("Crate", "Part", [6.0, 6.0, 6.0], [-18.0, 4.0, -30.0], [150, 110, 70]), false),
            ("Toon", part("Ball", "Part", [7.0, 7.0, 7.0], [-6.0, 5.0, -30.0], [240, 90, 80]), true),
            ("Force shield", part("Shield", "Part", [9.0, 9.0, 9.0], [7.0, 5.0, -30.0], [120, 180, 255]), true),
            ("Scrolling lava", part("Lava", "Part", [18.0, 1.0, 18.0], [26.0, 1.0, -34.0], [90, 40, 30]), false),
            ("Water ripples", part("Pond", "Part", [26.0, 4.0, 26.0], [56.0, 2.5, -34.0], [60, 140, 190]), false),
        ];
        for (name, b, ball) in show {
            let b = if ball { round(b) } else { b };
            let up = if name == "Water ripples" || name == "Scrolling lava" { 7.0 } else { 6.0 };
            d.dom.insert(ws, b.with_child(template(name).build()).with_child(label(name, up)));
        }
        d.dom.insert(ws, part("Inside the shield", "Part", [2.0, 4.0, 2.0], [7.0, 2.5, -30.0], [250, 200, 70]));
        // One shader for everything of a material.
        let materials = service(&d, "MaterialService");
        d.dom.insert(
            materials,
            InstanceBuilder::new("MaterialVariant")
                .with_name("Glowing stone")
                .with_property("BaseMaterial", Enum::from_u32(816))
                .with_child(
                    InstanceBuilder::new(CLASS)
                        .with_name("Veins")
                        .with_property("Attributes", Variant::Attributes(Attributes::from_iter([("Color".to_owned(), Variant::Color3(Color3::new(0.3, 1.0, 0.6)))])))
                        .with_property(
                            "Source",
                            "// Every part whose MaterialVariant is \"Glowing stone\" is drawn with this.\nfn surface(in: SurfaceInput) -> Surface {\n    var s = part_surface(in);\n    let vein = 1.0 - abs(fbm3(in.world_position * 0.35) * 2.0 - 1.0);\n    let beat = 0.6 + 0.4 * sin(TIME * 2.0 + in.world_position.x * 0.3);\n    s.emission = params.Color * smoothstep(0.93, 1.0, vein) * beat;\n    return s;\n}\n",
                        ),
                ),
        );
        for (i, h) in [9.0f32, 14.0, 6.0].into_iter().enumerate() {
            let b = part("Rock", "Part", [5.0, h, 5.0], [-46.0 - 7.0 * i as f32, h * 0.5 + 0.5, -32.0 + 4.0 * i as f32], [90, 95, 105]);
            let b = b.with_property("Material", Enum::from_u32(816)).with_property("MaterialVariant", "Glowing stone");
            d.dom.insert(ws, if i == 1 { b.with_child(label("A shader in a MaterialVariant", 9.0)) } else { b });
        }
        // Over the whole picture, off until their key is pressed.
        let lighting = service(&d, "Lighting");
        for t in TEMPLATES.iter().filter(|t| t.screen && !t.name.starts_with("New")) {
            d.dom.insert(lighting, t.build().with_property("Enabled", false));
        }
        let text = |code: &str| Variant::String(code.to_owned());
        let scripts = service(&d, "ServerScriptService");
        d.dom.insert(
            scripts,
            InstanceBuilder::new("Script").with_name("Hologram color").with_property(
                "Source",
                text("-- The attributes of a Shader are its parameters: change them whenever you like.\nlocal hologram = workspace.Globe.Hologram\n\nwhile true do\n\thologram:SetAttribute(\"Color\", Color3.fromHSV(os.clock() / 12 % 1, 0.7, 1))\n\ttask.wait(0.1)\nend\n"),
            ),
        );
        let starter = service(&d, "StarterGui");
        d.dom.insert(
            starter,
            InstanceBuilder::new("ScreenGui").with_name("Screen shaders").with_child(
                InstanceBuilder::new("TextLabel")
                    .with_name("Hint")
                    .with_property("AnchorPoint", Vector2::new(0.5, 1.0))
                    .with_property("Position", UDim2::new(rbx_dom_weak::types::UDim::new(0.5, 0), rbx_dom_weak::types::UDim::new(1.0, -80)))
                    .with_property("Size", UDim2::new(rbx_dom_weak::types::UDim::new(0.0, 700), rbx_dom_weak::types::UDim::new(0.0, 30)))
                    .with_property("BackgroundTransparency", 0.35f32)
                    .with_property("BackgroundColor3", Color3::new(0.05, 0.05, 0.08))
                    .with_property("TextColor3", Color3::new(1.0, 1.0, 1.0))
                    .with_property("TextSize", 16.0f32)
                    .with_property("Text", "Over the whole picture: Z vignette, X pixelate, C CRT, V outline")
                    .with_child(InstanceBuilder::new("LocalScript").with_name("Keys").with_property(
                        "Source",
                        text("local Lighting = game:GetService(\"Lighting\")\nlocal keys = {\n\t[Enum.KeyCode.Z] = \"Vignette and color grade\",\n\t[Enum.KeyCode.X] = \"Pixelate\",\n\t[Enum.KeyCode.C] = \"CRT\",\n\t[Enum.KeyCode.V] = \"Outline\",\n}\n\ngame:GetService(\"UserInputService\").InputBegan:Connect(function(input, processed)\n\tlocal name = keys[input.KeyCode]\n\tif name and not processed then\n\t\tlocal shader = Lighting[name]\n\t\tshader.Enabled = not shader.Enabled\n\tend\nend)\n"),
                    )),
            ),
        );
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/shaders.renge");
        d.save_to(&path).unwrap();
        let back = Document::open(&path).unwrap();
        assert_eq!(back.dom.descendants().filter(|i| i.class == CLASS).count(), 11);
    }
}
