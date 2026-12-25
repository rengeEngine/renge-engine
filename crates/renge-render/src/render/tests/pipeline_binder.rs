use super::PipelineBinder;

#[test]
fn binder_sets_pipeline_only_on_transitions() {
    // Dummy pipeline tokens. The binder compares by address, so draws reference the same slot.
    let pipes = [[1u8, 0, 0, 0], [2, 0, 0, 0]];
    // (slot, setter count after the draw): first draw, alternation, then repeats of the
    // bound pipeline (rows 3-4). A static/dynamic buffer switch reuses the pipeline, so it
    // is a repeat here: the binder never re-sets for a same-slot draw.
    let table = [(0, 1), (0, 1), (1, 2), (0, 3), (0, 3), (1, 4)];
    let mut binder = PipelineBinder::new();
    let mut bound = Vec::new();
    for (step, &(slot, sets)) in table.iter().enumerate() {
        binder.bind(&pipes[slot], |p| bound.push(*p));
        assert_eq!(bound.len(), sets, "setter count after draw {step}");
    }
    assert_eq!(bound, [pipes[0], pipes[1], pipes[0], pipes[1]]);

    let mut fresh = PipelineBinder::new();
    let mut fresh_sets = 0;
    fresh.bind(&pipes[0], |_| fresh_sets += 1);
    assert_eq!(fresh_sets, 1);
}
