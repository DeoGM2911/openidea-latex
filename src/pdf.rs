//! Splits a PDF into parts that fit in a message to the preview.

/// About 4 MiB as base64; OpenIDEA refuses messages over 8 MiB.
pub const PART_BYTES: usize = 3 << 20;

/// `pdf` as base64 parts, in order; none for an empty file.
pub fn parts(pdf: &[u8]) -> Vec<String> {
    pdf.chunks(PART_BYTES).map(base64).collect()
}

/// Whether the file was written to its end.
pub fn is_whole(pdf: &[u8]) -> bool {
    pdf[pdf.len().saturating_sub(1024)..].windows(5).any(|bytes| bytes == b"%%EOF")
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, byte| n << 8 | u32::from(*byte)) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(text: &str) -> Vec<u8> {
        const ABC: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let bits: Vec<u32> = text.trim_end_matches('=').chars().map(|c| ABC.find(c).unwrap() as u32).collect();
        bits.chunks(4)
            .flat_map(|four| {
                let n = four.iter().fold(0, |n, bits| n << 6 | bits) << (6 * (4 - four.len()));
                n.to_be_bytes()[1..four.len()].to_vec()
            })
            .collect()
    }

    #[test]
    fn standard_base64() {
        for (bytes, text) in [("M", "TQ=="), ("Ma", "TWE="), ("Man", "TWFu")] {
            assert_eq!(parts(bytes.as_bytes()), [text]);
        }
        assert_eq!(parts(&[0xfb, 0xff]), ["+/8="]);
    }

    #[test]
    fn a_large_pdf_arrives_whole() {
        let pdf: Vec<u8> = (0..7 << 20).map(|n: u32| (n * 7 % 251) as u8).collect();
        let parts = parts(&pdf);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|part| part.len() < 5 << 20));
        assert!(parts.iter().flat_map(|part| decode(part)).collect::<Vec<_>>() == pdf);
    }

    #[test]
    fn nothing_for_an_empty_file() {
        assert!(parts(b"").is_empty());
    }
}
