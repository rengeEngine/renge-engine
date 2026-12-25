// Dissolve: the part burns away as Amount goes from 0 (whole) to 1 (gone).
// Turn Loop off and set Amount from a script: shader:SetAttribute("Amount", 0.5)
fn surface(in: SurfaceInput) -> Surface {
    var s = part_surface(in);
    var amount = params.Amount;
    if (params.Loop) {
        amount = 0.5 - 0.5 * cos(TIME * 0.8);
    }
    let grain = fbm3(in.position * params.Detail);
    // A little past both ends, so 0 is whole and 1 is gone.
    let left = grain - mix(-0.02, 1.02, amount);
    if (left < 0.0) {
        discard;
    }
    let burn = 1.0 - smoothstep(0.0, 0.07, left);
    s.emission = params.EdgeColor * burn * 1.6;
    return s;
}
