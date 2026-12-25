// Stand-ins for what part.wgsl and screen.wgsl give the code, for checking it alone.
fn sunlight(world_position: vec3<f32>) -> f32 { return world_position.x; }
fn scene_color(uv: vec2<f32>) -> vec4<f32> { return uv.xyxy; }
fn scene_distance(uv: vec2<f32>) -> f32 { return uv.x; }
fn scene_position(uv: vec2<f32>) -> vec3<f32> { return uv.xyx; }
fn texture1(uv: vec2<f32>) -> vec4<f32> { return fwidth(uv.xyxy); }
fn texture2(uv: vec2<f32>) -> vec4<f32> { return fwidth(uv.xyxy); }
fn texture3(uv: vec2<f32>) -> vec4<f32> { return fwidth(uv.xyxy); }
fn texture4(uv: vec2<f32>) -> vec4<f32> { return fwidth(uv.xyxy); }
fn texture1_level(uv: vec2<f32>, level: f32) -> vec4<f32> { return uv.xyxy * level; }
fn texture2_level(uv: vec2<f32>, level: f32) -> vec4<f32> { return uv.xyxy * level; }
fn texture3_level(uv: vec2<f32>, level: f32) -> vec4<f32> { return uv.xyxy * level; }
fn texture4_level(uv: vec2<f32>, level: f32) -> vec4<f32> { return uv.xyxy * level; }
