//! Background work.
//!
//! A job runs on a named OS thread (`std::thread::Builder`).

/// Runs `f` on a named background thread.
///
pub fn spawn_named<F>(name: &str, f: F) -> Result<(), String>
where
    F: FnOnce() + Send + 'static,
{
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(f)
        .map(|_| ())
        .map_err(|e| format!("failed to spawn thread '{name}': {e}"))
}


