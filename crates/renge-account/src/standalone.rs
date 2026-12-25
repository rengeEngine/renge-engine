//! Standalone operation: renge never talks to Classic's servers.
//!
//! Native builds run with no Classic account. Places, assets, data stores and
//! avatars come from this computer, and multiplayer goes through Steam
//! (crates/renge-steam). Two things hold that up:
//!
//! - no stored session is ever loaded, so every feature takes its signed-out
//!   path (`session::load_cookie`);
//! - every HTTP agent connects through [`crate::http::agent_with_config`],
//!   whose connector refuses Classic's hosts before a socket is opened. A
//!   feature that still tries gets an error, not a connection.
//!
//! The browser build has no Steam and reads Studio's content through its own
//! relay, so it is not standalone.

/// Whether this build runs without Classic's servers.
pub const STANDALONE: bool = true;

/// Domains Classic serves the platform from. A host is Classic's when it is
/// one of these or below one.
const CLASSIC_DOMAINS: [&str; 6] =
    ["online.invalid", "rbxcdn.com", "rbx.com", "classiclabs.com", "classic.cn", "classic.qq.com"];

/// Whether `host` (no scheme, no port) belongs to Classic.
pub fn is_classic_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    CLASSIC_DOMAINS
        .iter()
        .any(|d| host.strip_suffix(d).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')))
}

/// Refuses a Classic host in a standalone build.
pub fn check_host(host: &str) -> Result<(), String> {
    if STANDALONE && is_classic_host(host) {
        return Err(format!("Renge Engine is standalone and does not connect to Classic ({host})"));
    }
    Ok(())
}

/// Why account features are off, for people.
pub const NO_ACCOUNT: &str = "Renge Engine is standalone: there is no Classic account";

/// Whether a menu or ribbon action exists only to reach Classic's servers.
/// Standalone builds leave these out of menus and refuse them by id.
pub fn is_cloud_action(action: &str) -> bool {
    STANDALONE
        && matches!(
            action,
            "open_classic"
                | "save_classic"
                | "save_classic_as"
                | "publish"
                | "publish_as"
                | "manage_audience"
                | "open_configs"
                | "publish_plugin"
                | "version_history"
                | "account"
                | "add_account"
                | "toolbox"
                | "drafts"
                // (Classic's servers do the generating)
                | "panel_generator"
                | "material_generator"
                | "generate_mesh"
                | "generate_texture"
        )
        || STANDALONE && action.starts_with("toolbox:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_hosts_are_told_from_lookalikes() {
        for host in ["online.invalid", "apis.online.invalid", "WWW.online.invalid", "c0.rbxcdn.com", "setup.rbxcdn.com.", "gamejoin.online.invalid"] {
            assert!(is_classic_host(host), "{host}");
            assert!(check_host(host).is_err(), "{host}");
        }
        for host in ["notonline.invalid", "online.invalid.example.org", "example.org", "127.0.0.1", "localhost", ""] {
            assert!(!is_classic_host(host), "{host}");
            assert!(check_host(host).is_ok(), "{host}");
        }
    }

    /// The refusal comes from the agent itself, whatever built the request.
    #[test]
    fn agents_refuse_classic_before_connecting() {
        let agent = crate::http::agent_with_config(ureq::Agent::config_builder().build());
        for url in ["https://users.online.invalid/v1/users/1", "http://setup.rbxcdn.com/version"] {
            let e = agent.get(url).call().expect_err("must not connect").to_string();
            assert!(e.contains("standalone"), "{url}: {e}");
        }
    }
}
