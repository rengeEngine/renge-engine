//! rbx_dom_weak is a common representation of the Roblox DOM for Rust. It's
//! designed to play nicely with the borrow checker and allows accessing
//! instances by ID in constant time.
//!
//! Constructing a new tree of instances is accomplished by first creating an
//! [`InstanceBuilder`] object that describes a tree of instances and then
//! wrapping it with an [`WeakDom`]:
//!
//! ```
//! use rbx_dom_weak::{InstanceBuilder, WeakDom};
//!
//! let dm = InstanceBuilder::new("DataModel");
//!
//! let mut dom = WeakDom::new(dm);
//!
//! println!("ID of DOM root is {:?}", dom.root_ref());
//! ```
//!
//! Once we have a tree, we can use [`WeakDom::insert`] and
//! [`WeakDom::get_by_ref`] to add instances to the tree and retrieve them.
//!
//! ```
//! use rbx_dom_weak::{InstanceBuilder, WeakDom};
//!
//! let mut dom = WeakDom::new(InstanceBuilder::new("DataModel"));
//!
//! // We can define properties using any type that can be converted to an
//! // rbx_dom_weak::types::Variant.
//! let http_service = InstanceBuilder::new("HttpService")
//!     .with_property("HttpEnabled", true);
//!
//! let http_service_id = dom.insert(dom.root_ref(), http_service);
//!
//! println!("HttpService has ID {:?}", http_service_id);
//! ```
//!
//! To change properties on an instance that's already present in the tree, use
//! [`WeakDom::get_by_ref_mut`]. Note that it isn't possible to add or remove
//! children through this method, use [`WeakDom::insert`] and
//! [`WeakDom::destroy`] instead.

#![deny(missing_docs)]

mod dom;
mod instance;
mod props;
mod viewer;

pub use rbx_types as types;

/// Bits of a ref that say how many instances this process made before it.
const SERIAL_BITS: u32 = 40;

/// A ref as a number for ordering (0 for none): instances come in the order
/// they were made. A client's copy of an instance has the server's number
/// (`copy_ref`), so every peer puts the same instances in the same order.
pub fn ref_order(r: types::Ref) -> u128 {
    // (Ref is a one-field struct around Option<NonZeroU128>: 0 = none.)
    const _: () = assert!(std::mem::size_of::<types::Ref>() == 16);
    let bits = unsafe { std::mem::transmute::<types::Ref, u128>(r) };
    bits.rotate_right(SERIAL_BITS)
}

/// The top `u64` of `ref_order`: the serial, then as much as fits of what
/// tells refs with the same serial apart.
pub fn ref_order_u64(r: types::Ref) -> u64 {
    (ref_order(r) >> 64) as u64
}

/// `RENGE_DETERMINISTIC=1` (test runs): refs are the same on every run of the
/// same place.
pub fn deterministic() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("RENGE_DETERMINISTIC").is_ok_and(|v| v == "1"))
}

/// What sets this process's refs apart from another's: random, and the same
/// on every run under `RENGE_DETERMINISTIC=1`. Never 0, so no ref is.
fn process_bits() -> u128 {
    use std::sync::OnceLock;
    static BITS: OnceLock<u128> = OnceLock::new();
    *BITS.get_or_init(|| {
        let random = unsafe { std::mem::transmute::<types::Ref, u128>(types::Ref::new()) };
        let top = if deterministic() { 1 << 47 } else { random >> 80 | 1 };
        top << 80
    })
}

thread_local! {
    static SCRATCH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Runs `f` with refs that do not come from the counter (random): for
/// throwaway documents, so how many of them a frame makes does not shift the
/// refs of the instances that follow.
pub fn with_scratch_refs<T>(f: impl FnOnce() -> T) -> T {
    SCRATCH.with(|c| c.set(c.get() + 1));
    let out = f();
    SCRATCH.with(|c| c.set(c.get() - 1));
    out
}

/// A referent for a new instance: the process's own bits, then a serial.
pub fn new_ref() -> types::Ref {
    if SCRATCH.with(|c| c.get()) > 0 {
        return types::Ref::new();
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let serial = NEXT.fetch_add(1, Ordering::Relaxed) & ((1 << SERIAL_BITS) - 1);
    types::Ref::some(process_bits() | serial as u128)
}

/// A referent for another peer's copy of `of`: a new one with the same place
/// in `ref_order`.
pub fn copy_ref(of: types::Ref) -> types::Ref {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let bits = unsafe { std::mem::transmute::<types::Ref, u128>(of) };
    let serial = bits & ((1 << SERIAL_BITS) - 1);
    let copy = NEXT.fetch_add(1, Ordering::Relaxed) & ((1 << SERIAL_BITS) - 1);
    types::Ref::some(process_bits() | (copy as u128) << SERIAL_BITS | serial)
}

#[cfg(test)]
mod ref_tests {
    use super::*;

    #[test]
    fn copies_of_instances_keep_their_order() {
        let made: Vec<_> = (0..100).map(|_| new_ref()).collect();
        assert!(made.is_sorted_by_key(|r| ref_order(*r)));
        // Copied in any order, twice.
        let mut copies: Vec<_> = made.iter().rev().chain(&made).map(|r| (copy_ref(*r), *r)).collect();
        copies.sort_by_key(|(c, _)| ref_order(*c));
        assert!(copies.is_sorted_by_key(|(_, r)| ref_order(*r)));
        assert!(copies.is_sorted_by_key(|(c, _)| ref_order_u64(*c)));
        let all: std::collections::HashSet<_> = copies.iter().map(|c| c.0).chain(made).collect();
        assert_eq!(all.len(), 300);
    }
}

pub use ahash::AHashMap;
pub use ustr::{ustr, Ustr, UstrMap, UstrSet};

pub use crate::{
    dom::WeakDom,
    instance::{Instance, InstanceBuilder},
    props::{same_variant, PropMap, PropTemplate},
    viewer::{DomViewer, ViewedInstance},
};

/// Helper trait that provides convenience methods for `AHashMap` and `UstrMap`.
pub trait HashMapExt {
    /// Constructs an empty map.
    fn new() -> Self;

    /// Constructs an empty map with at least the specified capacity.
    fn with_capacity(capacity: usize) -> Self;
}

impl<V> HashMapExt for UstrMap<V> {
    /// Creates an empty `UstrMap` using the default value for its hasher.
    fn new() -> Self {
        UstrMap::default()
    }

    /// Creates an empty `UstrMap` with at least the specified capacity using
    /// the default value for its hasher.
    fn with_capacity(capacity: usize) -> Self {
        UstrMap::with_capacity_and_hasher(capacity, Default::default())
    }
}

impl<K, V> HashMapExt for AHashMap<K, V> {
    /// Creates an empty `AHashMap` using the default value for its hasher.
    fn new() -> Self {
        AHashMap::default()
    }

    /// Creates an empty `AHashMap` with at least the specified capacity using
    /// the default value for its hasher.
    fn with_capacity(capacity: usize) -> Self {
        AHashMap::with_capacity_and_hasher(capacity, Default::default())
    }
}
