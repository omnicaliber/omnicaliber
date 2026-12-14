//! How one message becomes bytes on a worker's pipe, and back (ADR 0063).
use super::UniqueValue;
use crate::config::plugins::Encoding;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

/// The length before each `MessagePack` message.
pub(super) const PREFIX: usize = 4;
/// The nesting that `serde_json` accepts.
const DEPTH: usize = 128;

/// Serialize one message and what separates it from the next.
pub(crate) fn encode(encoding: Encoding, message: &impl Serialize) -> Result<Vec<u8>, String> {
    match encoding {
        Encoding::Json => {
            let line = serde_json::to_vec(message).map_err(|error| error.to_string())?;
            let mut line = escape_separators(line);
            line.push(b'\n');
            Ok(line)
        }
        Encoding::Msgpack => {
            let mut bytes = vec![0; PREFIX];
            message
                .serialize(&mut rmp_serde::Serializer::new(&mut bytes).with_struct_map())
                .map_err(|error| error.to_string())?;
            let length = u32::try_from(bytes.len() - PREFIX)
                .map_err(|_| "a MessagePack message can't exceed 4 GiB")?;
            bytes[..PREFIX].copy_from_slice(&length.to_be_bytes());
            Ok(bytes)
        }
    }
}

/// Parse one message, without its length prefix.
pub(super) fn decode(encoding: Encoding, bytes: &[u8]) -> Result<Value, String> {
    let UniqueValue(value) = match encoding {
        Encoding::Json => serde_json::from_slice(bytes).map_err(|error| error.to_string())?,
        Encoding::Msgpack => msgpack(bytes)?,
    };
    Ok(value)
}

fn msgpack<T: DeserializeOwned>(mut bytes: &[u8]) -> Result<T, String> {
    let mut deserializer = rmp_serde::Deserializer::new(&mut bytes);
    deserializer.set_max_depth(DEPTH);
    let value = T::deserialize(&mut deserializer).map_err(|error| error.to_string())?;
    if bytes.is_empty() {
        Ok(value)
    } else {
        Err("bytes follow the message".into())
    }
}

/// JSON allows U+2028 and U+2029 in a string, but Node's `readline` and others
/// end a line at them.
fn escape_separators(line: Vec<u8>) -> Vec<u8> {
    let mut escaped = Vec::new();
    let mut copied = 0;
    for at in memchr::memchr_iter(0xE2, &line) {
        let escape: &[u8] = match line.get(at + 1..at + 3) {
            Some([0x80, 0xA8]) => b"\\u2028",
            Some([0x80, 0xA9]) => b"\\u2029",
            _ => continue,
        };
        escaped.extend_from_slice(&line[copied..at]);
        escaped.extend_from_slice(escape);
        copied = at + 3;
    }
    if copied == 0 {
        return line;
    }
    escaped.extend_from_slice(&line[copied..]);
    escaped
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]
    use super::*;
    use serde_json::json;

    #[test]
    fn json_escapes_only_the_unicode_line_separators() {
        let text = json!({"text": "a\u{2028}b\u{2029}\u{2014}"});
        let line = encode(Encoding::Json, &text).unwrap();
        assert_eq!(
            String::from_utf8(line.clone()).unwrap(),
            "{\"text\":\"a\\u2028b\\u2029\u{2014}\"}\n"
        );
        assert_eq!(decode(Encoding::Json, &line).unwrap(), text);
        let plain = encode(Encoding::Json, &json!("\u{2014}")).unwrap();
        assert_eq!(plain, "\"\u{2014}\"\n".as_bytes());
    }

    #[test]
    fn msgpack_carries_the_same_values_as_json() {
        let message = json!({
            "text": "a\u{2028}\n\u{1F600}", "numbers": [0, -1, u64::MAX, i64::MIN, 0.1],
            "nested": {"empty": {}, "list": [null, true, false]},
        });
        let bytes = encode(Encoding::Msgpack, &message).unwrap();
        let (length, body) = bytes.split_at(PREFIX);
        assert_eq!(length, u32::try_from(body.len()).unwrap().to_be_bytes());
        assert_eq!(decode(Encoding::Msgpack, body).unwrap(), message);
    }

    #[test]
    fn msgpack_that_json_could_not_carry_is_an_error() {
        let repeated = [0x82, 0xA1, b'a', 1, 0xA1, b'a', 2];
        let error = decode(Encoding::Msgpack, &repeated).unwrap_err();
        assert!(error.contains("duplicate object key a"), "{error}");
        let mut nan = vec![0xCB];
        nan.extend_from_slice(&f64::NAN.to_be_bytes());
        let error = decode(Encoding::Msgpack, &nan).unwrap_err();
        assert!(error.contains("finite"), "{error}");
        let mut deep = vec![0x91; 200];
        deep.push(1);
        for invalid in [
            &[0xC4, 1, 0][..],         // Binary.
            &[0xD4, 1, 0],             // An extension type.
            &[0x81, 1, 1],             // A key that isn't a string.
            &[0x81, 0xC4, 1, b'a', 1], // A binary key.
            &[0xA1, 0xFF],             // Text that isn't UTF-8.
            &[0xA5, b'a'],             // Text that ends early.
            &[1, 1],                   // Two messages.
            &[],
            &deep,
        ] {
            decode(Encoding::Msgpack, invalid).unwrap_err();
        }
    }
}
