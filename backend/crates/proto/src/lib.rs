//! Generated protobuf messages and Connect RPC service stubs.
//!
//! Every proto package is a module behind a Cargo feature of the same name:
//! with the `wallet` feature, `tokuly_proto::wallet` is the package
//! `tokuly.wallet.v1` (`proto/tokuly/wallet`). A crate enables the packages
//! it names in its own code, so it compiles only the part of the API it uses
//! and is rebuilt only when that part changes:
//!
//! ```toml
//! tokuly-proto = { workspace = true, features = ["common", "wallet"] }
//! ```
//!
//! Each package is generated in a crate of its own (`tokuly-proto-wallet`,
//! `packages/wallet`), which depends on the crates of the packages it
//! imports: a change to a `.proto` recompiles that package and the ones
//! importing it, not the whole API. This crate puts them together under
//! [`tokuly`], mirroring the proto packages
//! (`tokuly_proto::tokuly::identity::v1::AuthService`); the short aliases
//! are what the rest of the workspace imports. The `client` feature adds the
//! generated Connect clients.
//!
//! Every message implements [`protovalidate_buffa::Validate`] with the
//! `buf.validate` rules of its proto (`docs/validation.md`).
#![allow(refining_impl_trait_internal, refining_impl_trait_reachable)]
#![allow(clippy::all)]

// `tokuly`, the aliases and `realtime` (see `build.rs`).
include!(concat!(env!("OUT_DIR"), "/_tokuly.rs"));

#[cfg(feature = "realtime")]
mod envelope;
mod events;

pub use events::RealtimeEvent;

/// Serialized `FileDescriptorSet` of the enabled packages and what they
/// import (for gRPC reflection).
pub const FILE_DESCRIPTOR_SET: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tokuly_descriptor.bin"));

pub use buffa;
pub use buffa_types;
pub use buffa_types::google::protobuf::Timestamp;
pub use protovalidate_buffa;
