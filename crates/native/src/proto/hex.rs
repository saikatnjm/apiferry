//! Bytes as hex, for binary WebSocket messages: what you type to send one ("de ad be ef",
//! "0xDE,0xAD" or "deadbeef" all work) and how received bytes are shown (a classic hex dump).

/// `[0xde, 0xad]` → `"de ad"`.
pub fn encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push(digit(b >> 4));
        s.push(digit(b & 15));
    }
    s
}

fn digit(n: u8) -> char {
    char::from(if n < 10 { b'0' + n } else { b'a' + n - 10 })
}

/// Hex text → bytes. Spaces, commas, new lines and `0x` prefixes are ignored.
pub fn decode(text: &str) -> Result<Vec<u8>, String> {
    let mut digits = Vec::with_capacity(text.len());
    for word in text.split(|c: char| c.is_whitespace() || c == ',') {
        let w = word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")).unwrap_or(word);
        for c in w.chars() {
            let v = c
                .to_digit(16)
                .ok_or_else(|| format!("\"{c}\" is not a hex digit (use 0-9 and a-f)"))?;
            digits.push(v as u8);
        }
    }
    if digits.len() % 2 == 1 {
        return Err("Hex needs two digits per byte: one digit is missing".into());
    }
    Ok(digits.chunks(2).map(|p| p[0] << 4 | p[1]).collect())
}

/// A hex dump: offset, 16 bytes in hex, and the printable characters.
pub fn dump(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (row, chunk) in bytes.chunks(16).enumerate() {
        let hex = encode(chunk);
        let text: String = chunk
            .iter()
            .map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '.' })
            .collect();
        out.push_str(&format!("{:08x}  {hex:<47}  {text}\n", row * 16));
    }
    if out.is_empty() {
        out.push_str("(no bytes)");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(decode(&encode(&all)), Ok(all));
        assert_eq!(encode(&[0xde, 0xad, 0x01]), "de ad 01");
    }

    #[test]
    fn decode_is_forgiving_about_layout() {
        assert_eq!(decode("DEADbeef"), Ok(vec![0xde, 0xad, 0xbe, 0xef]));
        assert_eq!(decode("0xde, 0xAD\n0x01"), Ok(vec![0xde, 0xad, 0x01]));
        assert_eq!(decode("  "), Ok(vec![]));
        assert!(decode("abc").unwrap_err().contains("two digits"));
        assert!(decode("zz").unwrap_err().contains("\"z\""));
    }

    #[test]
    fn dump_shows_offsets_and_text() {
        let d = dump(b"Hello, binary world!");
        let lines: Vec<&str> = d.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("00000000  48 65 6c 6c 6f"));
        assert!(lines[0].ends_with("Hello, binary wo"));
        assert!(lines[1].starts_with("00000010  72 6c 64 21"));
        assert_eq!(dump(&[]), "(no bytes)");
    }
}
