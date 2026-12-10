//! SHA-1, for telling whether a file is the one a git tree lists.
//!
//! Git names every file by the SHA-1 of `blob`, its length, a zero byte and its bytes, and
//! GitHub's listing of a commit's files gives that name beside each path. Like
//! [`sha256`](crate::sha256) it is used for *integrity*: the question is whether the bytes that
//! came are the bytes the listing names. SHA-1 is broken for collisions, so it says nothing
//! against someone who could choose the listed file; they could as well change the listing, and
//! it is the transfer's TLS that stands against them.

use alloc::{format, string::String};

/// The digest of `bytes`, lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];

    // The padded message: the input, an `80` byte, zeros, then the bit length big-endian.
    let mut msg = bytes.to_vec();
    let bits = (bytes.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (slot, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *slot = slot.wrapping_add(v);
        }
    }

    h.iter().map(|w| format!("{w:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// The vectors everyone checks a SHA-1 against.
    #[test]
    fn the_standard_vectors_come_out_right() {
        assert_eq!(hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        // 56 bytes: exactly the length that forces a second padding block.
        assert_eq!(
            hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    /// More than one block, and a length that is not a multiple of anything convenient.
    #[test]
    fn a_long_input_spans_blocks() {
        let million_a = vec![b'a'; 1_000_000];
        assert_eq!(hex(&million_a), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
    }

    /// The name git gives a file holding `hello` and a newline, as `git hash-object` prints it.
    #[test]
    fn a_git_blob_is_named_as_git_names_it() {
        assert_eq!(
            hex(b"blob 6\0hello\n"),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
    }
}
