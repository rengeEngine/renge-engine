//! A build without Steam's library: the same functions, none of which can
//! start a session.
use crate::link::Shared;
use crate::{Friend, Link, Mode, Peer, Status};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, Weak};

const NO_STEAM: &str = "This build of Renge Engine has no Steam support, so it can't play or edit together";

pub fn start() -> Result<(), String> {
    Err(NO_STEAM.into())
}

pub fn set_app_id(_: u32) {}

pub fn me() -> Option<Peer> {
    None
}

pub fn friends() -> Vec<Friend> {
    Vec::new()
}

pub fn invite(_lobby: u64, _friend: u64) {}

pub fn overlay() -> bool {
    false
}

pub fn invite_dialog(_lobby: u64) {}

pub fn take_join_request() -> Option<u64> {
    None
}

pub fn probe(_lobby: u64, done: impl FnOnce(Result<Mode, String>) + Send + 'static) {
    done(Err(NO_STEAM.into()));
}

pub(crate) fn host(_: Mode, _: &str, _: Weak<Mutex<Status>>, _: Sender<Link>) -> Result<(), String> {
    Err(NO_STEAM.into())
}

pub(crate) fn host_test(_: u64, _: Weak<Mutex<Status>>, _: Sender<Link>) -> Result<(), String> {
    Err(NO_STEAM.into())
}

pub(crate) fn join_test(_: u64, _: u64, _: Arc<Shared>, _: Arc<Mutex<Peer>>) -> Result<(), String> {
    Err(NO_STEAM.into())
}

pub(crate) fn join(_: u64, _: Mode, _: Arc<Shared>, _: Arc<Mutex<Peer>>) -> Result<(), String> {
    Err(NO_STEAM.into())
}
