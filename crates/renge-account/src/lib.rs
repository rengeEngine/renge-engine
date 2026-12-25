//! Classic account layer for renge (docs/AUTH.md).
//!
//! One sign-in: the `.RENGESECURITY` session cookie, from the login keyring
//! (or imported from `~/.config/renge/classic-cookie`). Signed in means
//! `users.online.invalid/v1/users/authenticated` accepted it. Over the session:
//! the profile, the avatar description, the account's experiences, asset
//! and place downloads, and state-changing calls with the X-CSRF-TOKEN
//! dance. Public assets also download anonymously ([`public_asset`]).
//!
//! Place saves and publishes also use the signed-in session.

pub mod config;
mod delivery;
pub mod permissions;
pub mod standalone;

pub mod api;
pub mod assistant;
pub mod code_assist;
pub mod generation;
mod asset_upload;
pub mod assets_cloud;
pub mod avatar;
pub mod badges;
pub mod characters;
pub mod cloud;
pub mod collaborators;
pub mod data;
pub mod game_settings;
pub mod monetization;
pub mod questionnaire;
pub mod http;
pub mod mock;
pub mod plugins;
pub mod quick_login;
pub mod session;
pub mod store;
pub mod web_social;


pub use api::{
    Client, SignedOut, VersionType,
};
pub use api::{headshots, public_asset, PlaceInfo, PublishResult, UniverseInfo};

pub use cloud::{
    parse_place_ref, CloudApi, CloudOrigin, CreatorKind, Endpoints, Experience, ExperienceSource, PlaceCache,
    SaveOutcome, TeamCreateStatus,
};
pub use cloud::{open_mode, OpenMode};

pub use config::{AccountConfig, Bookmark, SavedAccount};
pub use session::{CookieSource, Profile, ProfileCache, Session};
pub use session::{is_classic_https_url, AuthenticatedHttpResponse, Cookie};
pub use store::PublishKeyStore;

/// Errors produced by the account layer. Kept as plain strings so they can be
/// shown directly in the editor's Output panel; they never hold the cookie.
#[derive(Debug, Clone)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl Error {
    pub fn new(msg: impl Into<String>) -> Self {
        Error(msg.into())
    }
}

macro_rules! impl_from {
    ($($t:ty),*) => {$(
        impl From<$t> for Error {
            fn from(e: $t) -> Self { Error(e.to_string()) }
        }
    )*};
}
impl_from!(
    std::io::Error,
    serde_json::Error,
    toml::de::Error,
    toml::ser::Error
);
impl_from!(ureq::Error);
impl_from!(keyring::Error);

pub type Result<T> = std::result::Result<T, Error>;
