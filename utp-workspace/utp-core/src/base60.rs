use crate::error::UtpError;

/// 60 unambiguous ASCII characters for UTP sexagesimal encoding.
/// Excludes visually ambiguous characters (`0`, `I`, `O`, `l`).
pub const BASE60_ALPHABET: &[u8; 60] =
    b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz-_";

const RADIX: u16 = 60;

/// Maps an ASCII byte to its Base-60 digit value `0..60`.
#[must_use]
pub fn byte_to_digit(b: u8) -> Option<u8> {
    BASE60_ALPHABET
        .iter()
        .position(|&c| c == b)
        .map(|idx| idx as u8)
}

/// Validates that `s` is a well-formed 11-character Base-60 `handle_60`.
#[must_use]
pub fn is_valid_handle60(s: &str) -> bool {
    s.len() == 11 && s.bytes().all(|b| byte_to_digit(b).is_some())
}

/// Validates that `s` is a well-formed 61-character Base-60 `seal_360`.
#[must_use]
pub fn is_valid_seal360(s: &str) -> bool {
    s.len() == 61 && s.bytes().all(|b| byte_to_digit(b).is_some())
}

/// Encodes an unsigned big-endian byte slice into a fixed-width Base-60 string,
/// left-padded with `BASE60_ALPHABET[0]` (`'1'`).
#[must_use]
pub fn encode_bytes_fixed(bytes: &[u8], width: usize) -> String {
    let mut num = bytes.to_vec();
    let mut digits = Vec::with_capacity(width);

    while num.iter().any(|&b| b != 0) {
        let mut rem: u16 = 0;
        for byte in &mut num {
            let acc = (rem << 8) | u16::from(*byte);
            *byte = (acc / RADIX) as u8;
            rem = acc % RADIX;
        }
        digits.push(BASE60_ALPHABET[usize::from(rem)]);
    }

    while digits.len() < width {
        digits.push(BASE60_ALPHABET[0]);
    }
    digits.reverse();

    // All bytes come directly from BASE60_ALPHABET which is valid ASCII.
    String::from_utf8(digits).unwrap_or_default()
}

/// Decodes a Base-60 string into a fixed-size big-endian byte array `[u8; N]`.
pub fn decode_bytes_fixed<const N: usize>(input: &str) -> Result<[u8; N], UtpError> {
    let mut out = [0u8; N];
    for ch in input.chars() {
        if !ch.is_ascii() {
            return Err(UtpError::InvalidBase60Char { ch });
        }
        let Some(digit) = byte_to_digit(ch as u8) else {
            return Err(UtpError::InvalidBase60Char { ch });
        };

        let mut carry = u16::from(digit);
        for byte in out.iter_mut().rev() {
            let acc = u16::from(*byte) * RADIX + carry;
            *byte = (acc & 0xFF) as u8;
            carry = acc >> 8;
        }
        if carry != 0 {
            return Err(UtpError::Base60Overflow { bytes: N });
        }
    }
    Ok(out)
}

/// Encodes a `u64` into a fixed-width Base-60 string, left-padded with `'1'`.
#[must_use]
pub fn encode_u64_fixed(mut value: u64, width: usize) -> String {
    let mut digits = Vec::with_capacity(width);
    while value > 0 {
        let rem = (value % 60) as usize;
        value /= 60;
        digits.push(BASE60_ALPHABET[rem]);
    }
    while digits.len() < width {
        digits.push(BASE60_ALPHABET[0]);
    }
    digits.reverse();
    String::from_utf8(digits).unwrap_or_default()
}

/// Decodes a Base-60 string into a `u64`.
pub fn decode_u64(input: &str) -> Result<u64, UtpError> {
    let mut acc: u64 = 0;
    for ch in input.chars() {
        if !ch.is_ascii() {
            return Err(UtpError::InvalidBase60Char { ch });
        }
        let Some(digit) = byte_to_digit(ch as u8) else {
            return Err(UtpError::InvalidBase60Char { ch });
        };
        acc = acc
            .checked_mul(60)
            .and_then(|v| v.checked_add(u64::from(digit)))
            .ok_or(UtpError::Base60Overflow { bytes: 8 })?;
    }
    Ok(acc)
}
