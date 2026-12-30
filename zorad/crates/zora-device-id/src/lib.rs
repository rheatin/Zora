//! Zora v4 pure-Rust Device Identity, Dual-Stack Resolution, Reversible Merge
//! and Safe nftables Rule Emitter crate.
//!
//! - [`model`]: opaque `DeviceId`, typed MAC/IPv4/IPv6 parsers, `IdentityMode`,
//!   shared-MAC/AP-repeater detector and Docker/LAA detection.
//! - [`resolver`]: dual-stack `DeviceResolver` + reversible `device_aliases`
//!   merge/undo engine with monotonic `Instant` timestamps.
//! - [`nft_match`]: safe nftables match emitter (never emits `ether saddr` in
//!   `IdentityMode::Ip`; fails closed when no IPs are known).

pub mod error;
pub mod model;
pub mod nft_match;
pub mod resolver;

pub use error::DeviceError;
pub use model::{
    parse_ipv4, parse_ipv6, parse_mac, DeviceId, DeviceRecord, IdentityMode, MacAddr,
    SharedMacDetector, SHARED_MAC_ACTIVE_TTL_DEFAULT, SHARED_MAC_GRACE_DEFAULT,
};
pub use nft_match::{emit_match, emit_nft_match, NftRuleTarget};
pub use resolver::{DeviceResolver, MergeRecord, MergeUndoSnapshot, ResolverConfig};
