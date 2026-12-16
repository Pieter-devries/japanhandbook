//! Zero-dependency, 100% safe Pure-Rust wire-size optimizations:
//! - Lossless in-memory CSS minification (`minify_css`)
//! - Lossless inter-tag HTML whitespace minification (`minify_html`)
//! - RFC 1952 Gzip + RFC 1951 LZ77/Fixed-Huffman compression (`gzip_compress`)

/// Losslessly minify CSS in-memory while keeping `web/*.css` human-readable on disk.
///
/// Strips `/* ... */` comments, collapses whitespace runs outside quoted strings,
/// trims spaces immediately adjacent to `{`, `}`, `;`, and `,`, and drops redundant
/// trailing semicolons right before `}`. Preserves spaces inside `calc(...)`,
/// `@media (...)`, and selectors.
pub fn minify_css(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = Vec::with_capacity(len);
    let mut i = 0usize;
    let mut in_quote: Option<u8> = None;
    let mut pending_space = false;

    while i < len {
        let b = bytes[i];
        if let Some(q) = in_quote {
            out.push(b);
            if b == b'\\' && i + 1 < len {
                i += 1;
                out.push(bytes[i]);
            } else if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }

        // Skip /* ... */ comments
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }

        if b == b'"' || b == b'\'' {
            if pending_space && !out.is_empty() {
                if let Some(&prev) = out.last() {
                    if !matches!(prev, b'{' | b'}' | b';' | b',' | b'(' | b':') {
                        out.push(b' ');
                    }
                }
            }
            pending_space = false;
            in_quote = Some(b);
            out.push(b);
            i += 1;
            continue;
        }

        if b.is_ascii_whitespace() {
            pending_space = true;
            i += 1;
            continue;
        }

        if matches!(b, b'{' | b'}' | b';' | b',') {
            if b == b'}' && out.last() == Some(&b';') {
                out.pop();
            }
            pending_space = false;
            out.push(b);
            i += 1;
            continue;
        }

        if pending_space && !out.is_empty() {
            if let Some(&prev) = out.last() {
                if !matches!(prev, b'{' | b'}' | b';' | b',') {
                    out.push(b' ');
                }
            }
        }
        pending_space = false;
        out.push(b);
        i += 1;
    }

    out
}

/// Losslessly minify SSR HTML by removing newline-indented inter-tag whitespace
/// outside `<pre>`, `<code>`, `<textarea>`, and `<script>`.
///
/// Inline single spaces between tags on the same line (e.g. `</a> <a>`) are preserved.
pub fn minify_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut preserve_depth = 0usize;
    let mut rest = input;

    while let Some(lt) = rest.find('<') {
        let text = &rest[..lt];
        if preserve_depth > 0 {
            out.push_str(text);
        } else {
            append_collapsed_text(&mut out, text);
        }

        let after_lt = &rest[lt..];
        let Some(gt_rel) = after_lt.find('>') else {
            out.push_str(after_lt);
            return out;
        };
        let tag = &after_lt[..=gt_rel];
        out.push_str(tag);

        update_preserve_depth(tag, &mut preserve_depth);
        rest = &after_lt[gt_rel + 1..];
    }

    if !rest.is_empty() {
        if preserve_depth > 0 {
            out.push_str(rest);
        } else {
            append_collapsed_text(&mut out, rest);
        }
    }
    out
}

fn append_collapsed_text(out: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    if text.bytes().all(|b| b.is_ascii_whitespace()) {
        // Drop pure newline+indentation between block tags; keep inline spaces.
        if !text.contains('\n') && !text.contains('\r') {
            out.push(' ');
        }
        return;
    }
    let mut prev_ws = false;
    for ch in text.chars() {
        if ch.is_ascii_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
}

fn update_preserve_depth(tag: &str, depth: &mut usize) {
    let inner = tag.trim_start_matches('<').trim_end_matches('>').trim();
    if inner.starts_with('!') || inner.starts_with('?') {
        return;
    }
    let is_close = inner.starts_with('/');
    let name_src = if is_close {
        inner.trim_start_matches('/').trim()
    } else {
        inner
    };
    let name = name_src
        .split(|c: char| c.is_ascii_whitespace() || c == '/')
        .next()
        .unwrap_or("");
    if name.eq_ignore_ascii_case("pre")
        || name.eq_ignore_ascii_case("code")
        || name.eq_ignore_ascii_case("textarea")
        || name.eq_ignore_ascii_case("script")
    {
        if is_close {
            *depth = depth.saturating_sub(1);
        } else if !inner.ends_with('/') {
            *depth = depth.saturating_add(1);
        }
    }
}

// ---------- Pure-Rust RFC 1952 Gzip + RFC 1951 Fixed-Huffman LZ77 Deflate ----------

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            if (c & 1) != 0 {
                c = 0xEDB8_8320 ^ (c >> 1);
            } else {
                c >>= 1;
            }
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = CRC32_TABLE[((crc ^ u32::from(b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

struct BitWriter {
    buf: Vec<u8>,
    bit_buf: u64,
    bit_count: u32,
}

impl BitWriter {
    fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
            bit_buf: 0,
            bit_count: 0,
        }
    }

    #[inline]
    fn write_bits(&mut self, bits: u32, count: u32) {
        self.bit_buf |= u64::from(bits) << self.bit_count;
        self.bit_count += count;
        while self.bit_count >= 8 {
            self.buf.push((self.bit_buf & 0xFF) as u8);
            self.bit_buf >>= 8;
            self.bit_count -= 8;
        }
    }

    #[inline]
    fn write_huffman_msb(&mut self, code: u32, len: u32) {
        // RFC 1951 Huffman codes are packed MSB-first into the LSB-first bitstream.
        let rev = code.reverse_bits() >> (32 - len);
        self.write_bits(rev, len);
    }

    fn flush_byte(&mut self) {
        if self.bit_count > 0 {
            self.buf.push((self.bit_buf & 0xFF) as u8);
            self.bit_buf = 0;
            self.bit_count = 0;
        }
    }
}

#[inline]
fn write_fixed_lit_len(w: &mut BitWriter, sym: u32) {
    match sym {
        0..=143 => w.write_huffman_msb(0b0011_0000 + sym, 8),
        144..=255 => w.write_huffman_msb(0b1_1001_0000 + (sym - 144), 9),
        256..=279 => w.write_huffman_msb(sym - 256, 7),
        280..=287 => w.write_huffman_msb(0b1100_0000 + (sym - 280), 8),
        _ => {}
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];

const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

#[inline]
fn encode_match(w: &mut BitWriter, length: usize, distance: usize) {
    let len_u16 = length as u16;
    let mut li = 0usize;
    while li + 1 < LEN_BASE.len() && LEN_BASE[li + 1] <= len_u16 {
        li += 1;
    }
    write_fixed_lit_len(w, 257 + li as u32);
    let le = u32::from(LEN_EXTRA[li]);
    if le > 0 {
        w.write_bits(u32::from(len_u16 - LEN_BASE[li]), le);
    }

    let dist_u16 = distance as u16;
    let mut di = 0usize;
    while di + 1 < DIST_BASE.len() && DIST_BASE[di + 1] <= dist_u16 {
        di += 1;
    }
    w.write_huffman_msb(di as u32, 5);
    let de = u32::from(DIST_EXTRA[di]);
    if de > 0 {
        w.write_bits(u32::from(dist_u16 - DIST_BASE[di]), de);
    }
}

#[inline]
fn hash3(data: &[u8], pos: usize) -> usize {
    let v = (u32::from(data[pos]) << 16)
        | (u32::from(data[pos + 1]) << 8)
        | u32::from(data[pos + 2]);
    ((v.wrapping_mul(0x1E35_A7BD)) >> 18) as usize & 0x3FFF
}

/// Compress `input` into a standard RFC 1952 `gzip` stream using safe Pure-Rust
/// LZ77 hash-chain matching (32 KiB window) + RFC 1951 Fixed-Huffman Deflate.
pub fn gzip_compress(input: &[u8]) -> Vec<u8> {
    const WINDOW_SIZE: usize = 32_768;
    const WINDOW_MASK: usize = WINDOW_SIZE - 1;
    const HASH_SIZE: usize = 16_384;
    const MAX_CHAIN: usize = 24;
    const MAX_MATCH: usize = 258;
    const NICE_MATCH: usize = 64;

    let mut w = BitWriter::with_capacity((input.len() / 2).max(64));
    // RFC 1952 10-byte gzip header: ID1, ID2, CM=8 (deflate), FLG=0, MTIME=0, XFL=0, OS=255
    w.buf
        .extend_from_slice(&[0x1F, 0x8B, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0xFF]);

    // Single final fixed-Huffman deflate block: BFINAL=1, BTYPE=01 (LSB first -> 0b011)
    w.write_bits(0b011, 3);

    let len = input.len();
    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; WINDOW_SIZE];
    let mut pos = 0usize;

    while pos < len {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if pos + 3 <= len {
            let h = hash3(input, pos);
            let mut cand = head[h];
            prev[pos & WINDOW_MASK] = cand;
            head[h] = pos as u32;

            let max_len = MAX_MATCH.min(len - pos);
            let mut steps = 0usize;
            while cand != u32::MAX && steps < MAX_CHAIN {
                let cpos = cand as usize;
                let dist = pos.saturating_sub(cpos);
                if dist == 0 || dist > WINDOW_SIZE {
                    break;
                }
                if input[cpos] == input[pos]
                    && (best_len < 3 || input[cpos + best_len - 1] == input[pos + best_len - 1])
                {
                    let mut mlen = 1usize;
                    while mlen < max_len && input[cpos + mlen] == input[pos + mlen] {
                        mlen += 1;
                    }
                    if mlen >= 3 && mlen > best_len {
                        best_len = mlen;
                        best_dist = dist;
                        if best_len >= NICE_MATCH || best_len == max_len {
                            break;
                        }
                    }
                }
                let next_cand = prev[cpos & WINDOW_MASK];
                if next_cand >= cand {
                    break;
                }
                cand = next_cand;
                steps += 1;
            }
        }

        if best_len >= 3 {
            encode_match(&mut w, best_len, best_dist);
            let end = (pos + best_len).min(len);
            let mut p = pos + 1;
            while p + 3 <= len && p < end {
                let h = hash3(input, p);
                prev[p & WINDOW_MASK] = head[h];
                head[h] = p as u32;
                p += 1;
            }
            pos += best_len;
        } else {
            write_fixed_lit_len(&mut w, u32::from(input[pos]));
            pos += 1;
        }
    }

    // End-of-block symbol (256)
    write_fixed_lit_len(&mut w, 256);
    w.flush_byte();

    // RFC 1952 8-byte trailer: CRC32 + ISIZE (little-endian)
    let checksum = crc32(input);
    let isize_le = (input.len() as u32).to_le_bytes();
    w.buf.extend_from_slice(&checksum.to_le_bytes());
    w.buf.extend_from_slice(&isize_le);
    w.buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minify_css_preserves_tokens_calc_and_strings() {
        let src = r#"
/* Header comment */
:root {
  --bg-paper: #f7f4ed;
  --x: "hello /* not a comment */";
}
@media (min-width: 768px) {
  .foo {
    top: calc(var(--header-height) + var(--space-5));
    color: var(--ink-primary);
  }
}
"#;
        let out = String::from_utf8(minify_css(src)).unwrap();
        assert!(!out.contains("Header comment"));
        assert!(out.contains("--bg-paper: #f7f4ed"));
        assert!(out.contains("/* not a comment */"));
        assert!(out.contains("calc(var(--header-height) + var(--space-5))"));
        assert!(out.contains("@media (min-width: 768px){"));
        assert!(out.len() < src.len());
    }

    #[test]
    fn minify_html_collapses_indentation_but_preserves_pre_and_inline_space() {
        let src = "<div>\n      <span>Hello</span> <span>World</span>\n      <pre>line 1\n  line 2</pre>\n    </div>";
        let out = minify_html(src);
        assert_eq!(
            out,
            "<div><span>Hello</span> <span>World</span><pre>line 1\n  line 2</pre></div>"
        );
    }

    #[test]
    fn gzip_compress_produces_valid_rfc1952_stream() {
        let sample = "JapanHandbook official .go.jp verified guide content! ".repeat(80);
        let gz = gzip_compress(sample.as_bytes());
        assert_eq!(&gz[..3], &[0x1F, 0x8B, 0x08]);
        assert!(
            gz.len() < sample.len() / 5,
            "Expected strong compression on repeated text: {} vs {}",
            gz.len(),
            sample.len()
        );
        let n = gz.len();
        let trailer_len = u32::from_le_bytes([gz[n - 4], gz[n - 3], gz[n - 2], gz[n - 1]]);
        assert_eq!(trailer_len as usize, sample.len());
    }
}
