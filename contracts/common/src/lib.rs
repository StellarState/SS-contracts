//! Shared helpers for StellarSettle contracts.
//!
//! This is a plain library crate: it has no contract entrypoints and adds
//! nothing to a contract's WASM except the helpers it calls.
//!
//! - [`ttl`]: storage TTL constants and extension helpers.
//! - [`admin`]: admin storage and authorization helpers.
//! - [`math`]: checked basis point arithmetic with explicit rounding.
//!
//! See `docs/common_crate.md` for usage.

#![no_std]

pub mod admin;
pub mod math;
pub mod ttl;

#[cfg(test)]
mod test;
