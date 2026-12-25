//! What the Windows player needs beyond the code: the same main-thread stack
//! size as the editor (../../build.rs) and the engine's icon.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    println!("cargo:rustc-link-arg-bins={}", if msvc { "/STACK:8388608" } else { "-Wl,--stack,8388608" });
    let icon = "../../assets/icons/renge.ico";
    println!("cargo:rerun-if-changed={icon}");
    winresource::WindowsResource::new().set_icon(icon).compile().expect("compile Windows application icon");
}
