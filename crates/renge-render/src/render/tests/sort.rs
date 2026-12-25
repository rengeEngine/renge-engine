use super::sort_stable_by;

#[test]
fn index_sort_matches_a_stable_in_place_sort() {
    let mut seed = 7u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 24
    };
    for n in [0usize, 1, 2, 7, 64, 1000] {
        let v: Vec<(f32, u32)> = (0..n).map(|i| ((next() % 9) as f32, i as u32)).collect();
        let mut a = v.clone();
        a.sort_by(|x, y| y.0.total_cmp(&x.0));
        let mut b = v.clone();
        sort_stable_by(&mut b, |x, y| y.0.total_cmp(&x.0));
        assert_eq!(a, b);
    }
}
