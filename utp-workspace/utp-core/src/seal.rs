use serde::{Deserialize, Serialize};
use sha3::digest::{ExtendableOutput, Update, XofReader};
use sha3::Shake256;

use crate::base60::{encode_bytes_fixed, encode_u64_fixed};

/// Genesis `STS-360` seal (61 Base-60 zero-digits `'1'`).
pub const GENESIS_STS360: &str = "1111111111111111111111111111111111111111111111111111111111111";

/// Length of a full `STS-360` seal in Base-60 characters.
pub const SEAL_360_LEN: usize = 61;

/// Length of a context-safe 60-bit handle in Base-60 characters.
pub const HANDLE_60_LEN: usize = 11;

/// Output of `STS-360` cryptographic sealing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sts360Seal {
    /// Full 360-bit (45-byte) SHAKE256 digest encoded as exactly 61 Base-60 characters.
    pub seal_360: String,
    /// First 60 bits (`digest[0] & 0x0F` + `digest[1..8]`) encoded as exactly 11 Base-60 characters.
    pub handle_60: String,
}

/// Computes `STS-360 = SHAKE256(canonical_tablet || "|" || prev_seal)` squeezing 45 bytes (360 bits).
#[must_use]
pub fn compute_sts360(canonical_tablet: &str, prev_seal: &str) -> Sts360Seal {
    let mut hasher = Shake256::default();
    hasher.update(canonical_tablet.as_bytes());
    hasher.update(b"|");
    hasher.update(prev_seal.as_bytes());

    let mut reader = hasher.finalize_xof();
    let mut digest = [0u8; 45];
    reader.read(&mut digest);

    let seal_360 = encode_bytes_fixed(&digest, SEAL_360_LEN);

    let handle_bytes = [
        digest[0] & 0x0F,
        digest[1],
        digest[2],
        digest[3],
        digest[4],
        digest[5],
        digest[6],
        digest[7],
    ];
    let handle_val = u64::from_be_bytes(handle_bytes);
    let handle_60 = encode_u64_fixed(handle_val, HANDLE_60_LEN);

    Sts360Seal {
        seal_360,
        handle_60,
    }
}
