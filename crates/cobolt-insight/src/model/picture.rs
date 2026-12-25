// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The pictures of an insight (spec 117 §12.3), kept in it as data addresses, so a version, its page in any browser, a
//! batch run and an exported file all have them.

use std::collections::BTreeMap;

/// Pictures by name: `data:image/png;base64,…` or `data:image/jpeg;base64,…`.
pub type Pictures = BTreeMap<String, String>;

/// The most bytes of one picture's file.
pub const MAX_PICTURE: usize = 1024 * 1024;

/// The file a picture's address holds: a PNG or a JPEG. Or why it is not one, for the person who chose it.
pub fn picture_file(address: &str) -> Result<Vec<u8>, String> {
    let (png, body) = if let Some(b) = address.strip_prefix("data:image/png;base64,") {
        (true, b)
    } else if let Some(b) = address.strip_prefix("data:image/jpeg;base64,") {
        (false, b)
    } else {
        return Err("A picture is a PNG or a JPEG file.".into());
    };
    if body.len() / 4 * 3 > MAX_PICTURE + 3 {
        return Err("A picture has at most 1 MB.".into());
    }
    let file = decode(body).ok_or("The picture's data is damaged.")?;
    let start: &[u8] = if png { b"\x89PNG\r\n\x1a\n" } else { b"\xff\xd8\xff" };
    if file.starts_with(start) { Ok(file) } else { Err("The picture's data is not the kind of file it says.".into()) }
}

/// Base64 (RFC 4648), padded.
fn decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }
    let pad = bytes.iter().rev().take(2).take_while(|b| **b == b'=').count();
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for b in &bytes[..bytes.len() - pad] {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = (held << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_a_png_or_a_jpeg_and_what_it_says() {
        assert_eq!(decode("TWFu").unwrap(), b"Man");
        assert_eq!((decode("TWE=").unwrap(), decode("TQ==").unwrap()), (b"Ma".to_vec(), b"M".to_vec()));
        assert_eq!((decode("TWF"), decode("TW=u"), decode("")), (None, None, None));
        assert_eq!(picture_file("data:image/png;base64,iVBORw0KGgo=").unwrap(), b"\x89PNG\r\n\x1a\n");
        for (bad, why) in [
            ("https://example.com/a.png", "A picture is a PNG or a JPEG file."),
            ("data:image/svg+xml;base64,TWFu", "A picture is a PNG or a JPEG file."),
            ("data:image/jpeg;base64,iVBORw0KGgo=", "The picture's data is not the kind of file it says."),
            ("data:image/png;base64,iVBOR\"onload=x", "The picture's data is damaged."),
        ] {
            assert_eq!(picture_file(bad).unwrap_err(), why);
        }
        assert_eq!(picture_file(&format!("data:image/png;base64,{}", "A".repeat(MAX_PICTURE * 4 / 3 + 8))).unwrap_err(), "A picture has at most 1 MB.");
    }
}
