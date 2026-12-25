// Blur of what is out of focus.

// Studio BokehFarCoCFS: 45 taps on four rings, radius 0.014 *
// intensity * CoC squared, aspect corrected; reject foreground taps.
const DOF_DISK: array<vec2<f32>, 45> = array<vec2<f32>, 45>(
vec2<f32>(0.22490672767162322998046875, 0.16340430080890655517578125),
    vec2<f32>(-0.085906721651554107666015625, 0.2643937170505523681640625),
    vec2<f32>(-0.27799999713897705078125, 3.4044057403885696227487100973264e-17),
    vec2<f32>(-0.085906721651554107666015625, -0.2643937170505523681640625),
    vec2<f32>(0.22490672767162322998046875, -0.16340430080890655517578125),
    vec2<f32>(0.540000021457672119140625, 0.0),
    vec2<f32>(0.436869204044342041015625, 0.3174040615558624267578125),
    vec2<f32>(0.16686917841434478759765625, 0.5135705471038818359375),
    vec2<f32>(-0.16686917841434478759765625, 0.5135705471038818359375),
    vec2<f32>(-0.436869204044342041015625, 0.3174040615558624267578125),
    vec2<f32>(-0.540000021457672119140625, 6.6128748929759884316731399778178e-17),
    vec2<f32>(-0.436869204044342041015625, -0.3174040615558624267578125),
    vec2<f32>(-0.16686917841434478759765625, -0.5135705471038818359375),
    vec2<f32>(0.16686917841434478759765625, -0.5135705471038818359375),
    vec2<f32>(0.436869204044342041015625, -0.3174040615558624267578125),
    vec2<f32>(0.7651021480560302734375, 0.18858073651790618896484375),
    vec2<f32>(0.58982646465301513671875, 0.522540628910064697265625),
    vec2<f32>(0.279428660869598388671875, 0.7367928028106689453125),
    vec2<f32>(-0.094982899725437164306640625, 0.78225457668304443359375),
    vec2<f32>(-0.4476350247859954833984375, 0.64851129055023193359375),
    vec2<f32>(-0.6977393627166748046875, 0.3662018477916717529296875),
    vec2<f32>(-0.78799998760223388671875, 4.4644126152591019802973182351025e-16),
    vec2<f32>(-0.6977393627166748046875, -0.3662018477916717529296875),
    vec2<f32>(-0.4476350247859954833984375, -0.64851129055023193359375),
    vec2<f32>(-0.094982899725437164306640625, -0.78225457668304443359375),
    vec2<f32>(0.279428660869598388671875, -0.7367928028106689453125),
    vec2<f32>(0.58982646465301513671875, -0.522540628910064697265625),
    vec2<f32>(0.7651021480560302734375, -0.18858073651790618896484375),
    vec2<f32>(1.0, 0.0),
    vec2<f32>(0.93247222900390625, 0.3612416684627532958984375),
    vec2<f32>(0.73900890350341796875, 0.673695623874664306640625),
    vec2<f32>(0.4457383453845977783203125, 0.8951632976531982421875),
    vec2<f32>(0.09226836264133453369140625, 0.995734155178070068359375),
    vec2<f32>(-0.273662984371185302734375, 0.961825668811798095703125),
    vec2<f32>(-0.602634608745574951171875, 0.798017203807830810546875),
    vec2<f32>(-0.850217163562774658203125, 0.52643215656280517578125),
    vec2<f32>(-0.9829730987548828125, 0.18374951183795928955078125),
    vec2<f32>(-0.9829730987548828125, -0.18374951183795928955078125),
    vec2<f32>(-0.850217163562774658203125, -0.52643215656280517578125),
    vec2<f32>(-0.602634608745574951171875, -0.798017203807830810546875),
    vec2<f32>(-0.273662984371185302734375, -0.961825668811798095703125),
    vec2<f32>(0.09226836264133453369140625, -0.995734155178070068359375),
    vec2<f32>(0.4457383453845977783203125, -0.8951632976531982421875),
    vec2<f32>(0.73900890350341796875, -0.673695623874664306640625),
    vec2<f32>(0.93247222900390625, -0.3612416684627532958984375));
const DOF_CHEAP_DISK: array<vec2<f32>, 27> = array<vec2<f32>, 27>(
    vec2<f32>(0.5400000215, 0),
    vec2<f32>(0.436869204, 0.3174040616),
    vec2<f32>(0.1668691784, 0.5135705471),
    vec2<f32>(-0.1668691784, 0.5135705471),
    vec2<f32>(-0.436869204, 0.3174040616),
    vec2<f32>(-0.5400000215, 6.612874893e-17),
    vec2<f32>(-0.436869204, -0.3174040616),
    vec2<f32>(-0.1668691784, -0.5135705471),
    vec2<f32>(0.1668691784, -0.5135705471),
    vec2<f32>(0.436869204, -0.3174040616),
    vec2<f32>(1, 0),
    vec2<f32>(0.932472229, 0.3612416685),
    vec2<f32>(0.7390089035, 0.6736956239),
    vec2<f32>(0.4457383454, 0.8951632977),
    vec2<f32>(0.09226836264, 0.9957341552),
    vec2<f32>(-0.2736629844, 0.9618256688),
    vec2<f32>(-0.6026346087, 0.7980172038),
    vec2<f32>(-0.8502171636, 0.5264321566),
    vec2<f32>(-0.9829730988, 0.1837495118),
    vec2<f32>(-0.9829730988, -0.1837495118),
    vec2<f32>(-0.8502171636, -0.5264321566),
    vec2<f32>(-0.6026346087, -0.7980172038),
    vec2<f32>(-0.2736629844, -0.9618256688),
    vec2<f32>(0.09226836264, -0.9957341552),
    vec2<f32>(0.4457383454, -0.8951632977),
    vec2<f32>(0.7390089035, -0.6736956239),
    vec2<f32>(0.932472229, -0.3612416685)
);
fn dof_coc(uv: vec2<f32>) -> f32 {
    let d = fx_distance(uv);
    let far = clamp((d - g.dof.x - g.dof.y - 0.5) / d, 0.0, 1.0);
    let near = clamp((g.dof.x - g.dof.y + 0.5 - d) / d, 0.0, 1.0);
    // Preserve which side of focus produced the CoC through the half-size pass.
    // BokehFarCoCFS uses its far radius parameter, independently of near.
    return select(select(0.0, far, g.dof.w > 0.0), -near, near > 0.0 && g.dof.z > 0.0);
}
@fragment fn fs_dof_h(in: PostOut) -> @location(0) vec4<f32> {
    // DOFFullscreenFarFieldCoCFS decodes scene RGB squared times exposure.
    // The renderer stores that radiance directly in its floating-point target.
    let c = textureSampleLevel(hdr_tex, hdr_sampler, in.uv, 0.0).rgb;
    return vec4<f32>(c, dof_coc(in.uv));
}
// Native CPU writer Studio: reduction footprint
// is the fraction removed along each axis, normalized by full viewport width.
fn near_reduction_params() -> vec2<f32> {
    let full = vec2<f32>(textureDimensions(fx_depth_ms));
    let quarter = max(floor((full + (full % 2.0)) / 4.0), vec2<f32>(1.0));
    return vec2<f32>(2.0 * (full.x - quarter.x), full.x - quarter.y) / full.x;
}
// The shared far prepare stores squared color. Undo it at texel centers
// before linear filtering, then square the filtered color as native H4 does.
fn near_color(uv: vec2<f32>) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(hdr_tex));
    let p = uv * vec2<f32>(size) - 0.5;
    let b = vec2<i32>(floor(p)); let f = fract(p);
    let hi = size - vec2<i32>(1);
    let a = sqrt(max(textureLoad(hdr_tex,clamp(b,vec2<i32>(0),hi),0).rgb,vec3<f32>(0)));
    let c = sqrt(max(textureLoad(hdr_tex,clamp(b+vec2<i32>(1,0),vec2<i32>(0),hi),0).rgb,vec3<f32>(0)));
    let d = sqrt(max(textureLoad(hdr_tex,clamp(b+vec2<i32>(0,1),vec2<i32>(0),hi),0).rgb,vec3<f32>(0)));
    let e = sqrt(max(textureLoad(hdr_tex,clamp(b+vec2<i32>(1,1),vec2<i32>(0),hi),0).rgb,vec3<f32>(0)));
    return mix(mix(a,c,f.x),mix(d,e,f.x),f.y);
}
@fragment fn fs_near_h(in: PostOut) -> @location(0) vec4<f32> {
    let full = vec2<f32>(textureDimensions(fx_depth_ms));
    let quarter_width = max(floor((full.x + (full.x % 2.0)) / 4.0), 1.0);
    let dx = near_reduction_params().x / quarter_width;
    let uv_max = vec2<f32>(1.0) - 0.5 / vec2<f32>(quarter_width, full.y);
    var color = vec3<f32>(0.0); var coc = 0.0;
    for (var i=0; i<4; i++) {
        let uv = min(in.uv + vec2<f32>((f32(i)-1.5)*dx,0.0), uv_max);
        let c = near_color(uv);
        let d = fx_distance(uv);
        color += c*c * 0.25;
        coc = max(coc, clamp((g.dof.x-g.dof.y+0.5-d)/d,0.0,1.0));
    }
    return vec4<f32>(color,coc);
}
@fragment fn fs_near_v(in: PostOut) -> @location(0) vec4<f32> {
    let full = vec2<f32>(textureDimensions(fx_depth_ms));
    let quarter = max(floor((full + (full % 2.0)) / 4.0), vec2<f32>(1.0));
    let dy = near_reduction_params().y / quarter.y;
    let uv_max = vec2<f32>(1.0) - 0.5 / vec2<f32>(quarter.x, full.y);
    let a = textureSampleLevel(hdr_tex,hdr_sampler,min(in.uv+vec2<f32>(0.0,0.5*dy),uv_max),0.0);
    let b = textureSampleLevel(hdr_tex,hdr_sampler,min(in.uv-vec2<f32>(0.0,0.5*dy),uv_max),0.0);
    return vec4<f32>((a.rgb+b.rgb)*0.5,max(a.a,b.a));
}
@fragment fn fs_near_mask0(in: PostOut) -> @location(0) vec4<f32> {
    let step = vec2<f32>(1.0,0.0) / vec2<f32>(textureDimensions(hdr_tex)) * near_reduction_params().x;
    let a = textureSampleLevel(hdr_tex,hdr_sampler,in.uv,0.0).a;
    let b = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+step,0.0).a;
    let c = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+2.0*step,0.0).a;
    let d = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-step,0.0).a;
    let e = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-2.0*step,0.0).a;
    return vec4<f32>(max(a,max(max(b,c),max(d,e))));
}
@fragment fn fs_near_mask1(in: PostOut) -> @location(0) vec4<f32> {
    let step = vec2<f32>(0.0,1.0) / vec2<f32>(textureDimensions(hdr_tex)) * near_reduction_params().y;
    let a = textureSampleLevel(hdr_tex,hdr_sampler,in.uv,0.0).r;
    let b = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+step,0.0).r;
    let c = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+2.0*step,0.0).r;
    let d = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-step,0.0).r;
    let e = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-2.0*step,0.0).r;
    return vec4<f32>(max(a,max(max(b,c),max(d,e))));
}
@fragment fn fs_near_mask2(in: PostOut) -> @location(0) vec4<f32> {
    let step = vec2<f32>(1.0,0.0) / vec2<f32>(textureDimensions(hdr_tex)) * g.dof.z;
    let a = textureSampleLevel(hdr_tex,hdr_sampler,in.uv,0.0).r;
    let b = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+step,0.0).r;
    let c = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+2.0*step,0.0).r;
    let d = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-step,0.0).r;
    let e = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-2.0*step,0.0).r;
    return vec4<f32>(max(a,max(max(b,c),max(d,e))));
}
@fragment fn fs_near_mask3(in: PostOut) -> @location(0) vec4<f32> {
    let step = vec2<f32>(0.0,1.0) / vec2<f32>(textureDimensions(hdr_tex)) * g.dof.z;
    let a = textureSampleLevel(hdr_tex,hdr_sampler,in.uv,0.0).r;
    let b = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+step,0.0).r;
    let c = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+2.0*step,0.0).r;
    let d = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-step,0.0).r;
    let e = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-2.0*step,0.0).r;
    return vec4<f32>(max(a,max(max(b,c),max(d,e))));
}
@fragment fn fs_near_mask4(in: PostOut) -> @location(0) vec4<f32> {
    let step = vec2<f32>(1.0,0.0) / vec2<f32>(textureDimensions(hdr_tex)) * g.dof.z;
    let a = textureSampleLevel(hdr_tex,hdr_sampler,in.uv,0.0).r;
    let b = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+step,0.0).r;
    let c = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+2.0*step,0.0).r;
    let d = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-step,0.0).r;
    let e = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-2.0*step,0.0).r;
    return vec4<f32>(min(a,min(max(b,c),min(d,e))));
}
@fragment fn fs_near_mask5(in: PostOut) -> @location(0) vec4<f32> {
    let step = vec2<f32>(0.0,1.0) / vec2<f32>(textureDimensions(hdr_tex)) * g.dof.z;
    let a = textureSampleLevel(hdr_tex,hdr_sampler,in.uv,0.0).r;
    let b = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+step,0.0).r;
    let c = textureSampleLevel(hdr_tex,hdr_sampler,in.uv+2.0*step,0.0).r;
    let d = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-step,0.0).r;
    let e = textureSampleLevel(hdr_tex,hdr_sampler,in.uv-2.0*step,0.0).r;
    return vec4<f32>(min(a,min(max(b,c),min(d,e))));
}
// Executed native event700 (completion-shader-700.spv). Keep the second
// predicate's color red channel: this is the actual register value flow.
@fragment fn fs_near_edge(in: PostOut) -> @location(0) vec4<f32> {
    let step = 1.0 / vec2<f32>(textureDimensions(hdr_tex));
    let center = textureSampleLevel(hdr_tex,hdr_sampler,in.uv,0.0);
    let threshold = textureSampleLevel(bloom_tex,hdr_sampler,in.uv,0.0).r * 1.05;
    let offsets = array<vec2<f32>,4>(vec2<f32>(-1.0,-1.0),vec2<f32>(1.0,-1.0),vec2<f32>(-1.0,1.0),vec2<f32>(1.0,1.0));
    var sum = center.rgb; var count = 1.0;
    for (var i=0;i<4;i++) {
        let uv = in.uv + offsets[i]*step;
        let color = textureSampleLevel(hdr_tex,hdr_sampler,uv,0.0).rgb;
        let mask = textureSampleLevel(bloom_tex,hdr_sampler,uv,0.0).r;
        if (threshold >= select(mask,color.r,i==1)) { sum += color; count += 1.0; }
    }
    return vec4<f32>(sum/count,center.a);
}
@fragment fn fs_near_bokeh(in: PostOut) -> @location(0) vec4<f32> {
    let center = textureSampleLevel(hdr_tex,hdr_sampler,in.uv,0.0);
    let size = vec2<f32>(textureDimensions(hdr_tex));
    let mask = textureSampleLevel(bloom_tex,hdr_sampler,in.uv,0.0).r;
    let radius = mask*mask*g.dof.z;
    let scale = vec2<f32>(size.y/size.x,1.0)*0.014;
    var sum = center; var weight = mask*mask;
    for (var i=0; i<45; i++) {
        let uv = in.uv + DOF_DISK[i]*radius*scale;
        let t = textureSampleLevel(hdr_tex,hdr_sampler,uv,0.0);
        if (all(uv>=vec2<f32>(0.0)) && all(uv<=vec2<f32>(1.0))) {sum += t*t.a; weight += t.a;}
    }
    return sum*clamp(1.0/(weight+0.001),0.0,1.0);
}
@fragment fn fs_near_tent(in: PostOut) -> @location(0) vec4<f32> {
    let step = 0.5/vec2<f32>(textureDimensions(hdr_tex));
    return (textureSampleLevel(hdr_tex,hdr_sampler,in.uv+step,0.0)+textureSampleLevel(hdr_tex,hdr_sampler,in.uv-step,0.0)+textureSampleLevel(hdr_tex,hdr_sampler,in.uv+step*vec2<f32>(1.0,-1.0),0.0)+textureSampleLevel(hdr_tex,hdr_sampler,in.uv+step*vec2<f32>(-1.0,1.0),0.0))*0.25;
}
// Studio picks each side's DoF path by its intensity (Windows 0.744: far
// Studio reads, near Studio reads; checks/dof-intensity):
// below 0.22 the full-resolution CheapBokehFS pass Studio,
// radius 1.4 × intensity, weight CoC²; from 0.22 the reduced
// chain, radius = intensity, resolve weight (1.5 CoC)² (DOFResolveFar/NearFS).
const DOF_CHEAP_BELOW: f32 = 0.22;
fn dof_radius(coc: f32, intensity: f32) -> f32 {
    return coc * coc * intensity * select(1.0, 1.4, intensity < DOF_CHEAP_BELOW);
}
fn dof_weight(coc: f32, intensity: f32) -> f32 {
    let a = select(min(coc * 1.5, 1.0), coc, intensity < DOF_CHEAP_BELOW);
    return select(0.0, a * a, intensity > 0.0 && coc > 0.0);
}
@fragment fn fs_dof_v(in: PostOut) -> @location(0) vec4<f32> {
    let center = textureSampleLevel(hdr_tex, hdr_sampler, in.uv, 0.0);
    // Near pixels (negative CoC) take this pass only on the cheap path; the
    // near chain (fs_near_*, fs_post) covers NearIntensity from 0.22.
    let near = center.a < 0.0 && g.dof.z > 0.0 && g.dof.z < DOF_CHEAP_BELOW;
    let side = select(1.0, -1.0, near);
    let c = max(center.a * side, 0.0);
    let coc2 = c * c;
    let size = vec2<f32>(textureDimensions(hdr_tex));
    let scale = vec2<f32>(size.y / size.x, 1.0) * 0.014;
    let intensity = select(g.dof.w, g.dof.z, near);
    let radius = dof_radius(c, intensity);
    var sum = center * coc2;
    var weight = coc2;
    for (var i = 0; i < 27; i++) {
        let offset = DOF_CHEAP_DISK[i] * radius;
        let uv = in.uv + offset * scale;
        let tap = textureSampleLevel(hdr_tex, hdr_sampler, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
        let coc = max(tap.a * side, 0.0);
        if (all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0))) {
            sum += tap*coc;
            weight += coc;
        }
    }
    let blurred = sum * clamp(1.0 / (weight + 0.001), 0.0, 1.0);
    // The far chain blends in its resolve (fs_post): hand it the bokeh.
    if (!near && intensity >= DOF_CHEAP_BELOW) {
        return vec4<f32>(select(center.rgb, blurred.rgb, c > 0.0), center.a);
    }
    // CheapBokehFS: mix(center*(1+a), blurred*a, a) = mix(center, blurred, a*a).
    return vec4<f32>(mix(center.rgb, blurred.rgb, dof_weight(c, intensity)), center.a);
}

