//! Saves a local .renge as a Saved (unpublished) version of a place you own,
//! through the same path as File > Save to Classic. Writes to Classic: point
//! it only at a scratch place. usage: place_upload UNIVERSE PLACE FILE
fn main() {
    let mut a = std::env::args().skip(1);
    let universe: u64 = a.next().unwrap().parse().unwrap();
    let place: u64 = a.next().unwrap().parse().unwrap();
    let bytes = std::fs::read(a.next().unwrap()).unwrap();
    let c = renge_account::Client::open(renge_account::AccountConfig::load().unwrap()).unwrap();
    let api = renge_account::cloud::CloudApi { session: c.session, ep: Default::default() };
    let t = std::time::Instant::now();
    let r = api.upload_place(universe, place, &bytes, false, renge_account::VersionType::Saved);
    println!("{} bytes -> {r:?} in {:?}", bytes.len(), t.elapsed());
}
