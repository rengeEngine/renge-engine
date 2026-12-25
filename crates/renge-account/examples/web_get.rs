//! GET a Classic web URL with the signed-in session and print status + body (read-only).
fn main() {
    let url = std::env::args().nth(1).unwrap();
    let c = renge_account::Client::open(renge_account::AccountConfig::load().unwrap()).unwrap();
    let (st, t) = c.session.get(&url).unwrap();
    println!("{st} {t}");
}
