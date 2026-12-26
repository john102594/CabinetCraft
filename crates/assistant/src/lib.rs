//! AI connectors and per-document chat memory for CabinetCraft.
//!
//! The crate is independent of the GUI: it owns connector profiles, provider streaming clients
//! and the on-disk conversation store. The desktop app is a thin adapter over it.

pub mod chat;
pub mod config;
pub mod store;
