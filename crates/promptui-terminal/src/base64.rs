//! Minimal, allocation-bounded base64 used by OSC 52, OSC 7501, and OSC 1337.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes bytes as standard base64 with `=` padding.
pub(crate) fn encode(input: &[u8]) -> String {
    let mut output = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        let bits = (u32::from(first) << 16) | (u32::from(second) << 8) | u32::from(third);
        output.push(char::from(ALPHABET[((bits >> 18) & 0x3f) as usize]));
        output.push(char::from(ALPHABET[((bits >> 12) & 0x3f) as usize]));
        if chunk.len() > 1 {
            output.push(char::from(ALPHABET[((bits >> 6) & 0x3f) as usize]));
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(char::from(ALPHABET[(bits & 0x3f) as usize]));
        } else {
            output.push('=');
        }
    }
    output
}

/// Decodes standard base64.
///
/// Returns `None` for non-ASCII input, invalid characters, bad padding, or
/// a length that is not a multiple of four.
pub(crate) fn decode(input: &str) -> Option<Vec<u8>> {
    if !input.is_ascii() || !input.len().is_multiple_of(4) {
        return None;
    }
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(input.len() / 4 * 3);
    for (index, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let last = index + 1 == bytes.len() / 4;
        let a = decode_byte(chunk[0])?;
        let b = decode_byte(chunk[1])?;
        if chunk[2] == b'=' {
            if !last || chunk[3] != b'=' || (b & 0x0f) != 0 {
                return None;
            }
            output.push((a << 2) | (b >> 4));
            continue;
        }
        let c = decode_byte(chunk[2])?;
        if chunk[3] == b'=' {
            if !last || (c & 0x03) != 0 {
                return None;
            }
            output.push((a << 2) | (b >> 4));
            output.push((b << 4) | (c >> 2));
            continue;
        }
        let d = decode_byte(chunk[3])?;
        output.push((a << 2) | (b >> 4));
        output.push((b << 4) | (c >> 2));
        output.push((c << 6) | d);
    }
    Some(output)
}

fn decode_byte(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for input in [
            &b""[..],
            b"f",
            b"fo",
            b"foo",
            b"foob",
            b"fooba",
            b"foobar",
            b"hello world",
            b"\x00\xff\x10",
        ] {
            let encoded = encode(input);
            assert_eq!(decode(&encoded).as_deref(), Some(input));
        }
    }

    #[test]
    fn matches_known_vectors() {
        assert_eq!(encode(b""), "");
        assert_eq!(encode(b"f"), "Zg==");
        assert_eq!(encode(b"fo"), "Zm8=");
        assert_eq!(encode(b"foo"), "Zm9v");
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(decode("5LiW55WM").as_deref(), Some("世界".as_bytes()));
    }

    #[test]
    fn rejects_invalid_input() {
        assert!(decode("Zg=").is_none());
        assert!(decode("Zg===").is_none());
        assert!(decode("Z===").is_none());
        assert!(decode("!!!!").is_none());
        assert!(decode("Zg==Zg==").is_none());
        assert!(decode("Zg==\n").is_none());
    }
}
