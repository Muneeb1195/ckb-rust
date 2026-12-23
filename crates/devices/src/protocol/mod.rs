//! Wire protocols for Corsair devices.
//!
//! Pure packet encoding/decoding only - no USB I/O here. The daemon owns the
//! transport and feeds bytes through these codecs.

pub mod bragi;
pub mod legacy;
pub mod nxp;
