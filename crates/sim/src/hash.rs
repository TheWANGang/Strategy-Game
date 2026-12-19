//! Stable integer hashing for divergence checks.
//!
//! This is not a cryptographic hash. Commitments and proofs use a real one
//! outside the sim; here the hash only has to be stable across platforms so
//! that two copies of the same state can be compared cheaply.

/// FNV-1a 64-bit offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// FNV-1a over `bytes`: the same bytes give the same value on every platform.
pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}
