// Adapted from OpenRage (5f5c0d5); see LICENSE-OpenRage.txt.
use thiserror::Error;

#[derive(Debug, Error)]
pub(super) enum CodecError {
    #[error("Malformed LZ4 stream at {at}: {why}")]
    Malformed { at: usize, why: &'static str },
    #[error("LZ4 output of {decoded} bytes exceeds the {cap} byte limit")]
    TooLarge { decoded: usize, cap: usize },
}
const MAC: usize = 32;

/// Decode the LZ4 block format as the game's `LZ4_decompress_safe` at `0x142220A50` does, with
/// the one deviation that build allows: a match offset of zero fills the match with the zeroed
/// bytes the destination was cleared to before the decode.
pub fn lz4_decompress(src: &[u8], cap: usize) -> Result<Vec<u8>, CodecError> {
    let malformed = |why: &'static str, at: usize| CodecError::Malformed { why, at };
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let token = src[i];
        i += 1;
        let mut literals = token as usize >> 4;
        if literals >= 15 {
            loop {
                let more = *src
                    .get(i)
                    .ok_or(malformed("a literal length runs past the stream", i))?;
                i += 1;
                literals += more as usize;
                if more != 0xFF {
                    break;
                }
            }
        }
        let end = i
            .checked_add(literals)
            .filter(|end| *end <= src.len())
            .ok_or(malformed("the literals run past the stream", i))?;
        if out.len() + literals > cap {
            return Err(CodecError::TooLarge {
                decoded: out.len() + literals,
                cap,
            });
        }
        out.extend_from_slice(&src[i..end]);
        i = end;
        if i == src.len() {
            return Ok(out); // the last sequence: literals alone, no match
        }
        let offset = u16::from_le_bytes(std::array::from_fn(|k| {
            *src.get(i + k)
                .ok_or(malformed("a match offset runs past the stream", i + k))
                .unwrap()
        })) as usize;
        i += 2;
        let mut matchlen = (token & 0xF) as usize + 4;
        if token & 0xF == 15 {
            loop {
                let more = *src
                    .get(i)
                    .ok_or(malformed("a match length runs past the stream", i))?;
                i += 1;
                matchlen += more as usize;
                if more != 0xFF {
                    break;
                }
            }
        }
        if offset > out.len() {
            return Err(malformed(
                "a match offset reaches before the output's start",
                i - 2,
            ));
        }
        let out_end = out.len() + matchlen;
        if out_end > cap {
            return Err(CodecError::TooLarge {
                decoded: out_end,
                cap,
            });
        }
        if offset == 0 {
            out.resize(out_end, 0);
        } else {
            let start = out_end - matchlen;
            out.resize(out_end, 0);
            for k in 0..matchlen {
                let byte = out[start + k - offset];
                out[start + k] = byte;
            }
        }
    }
    Ok(out)
}

/// The LZ4 block format's shortest match, and the longest offset a 16-bit field can state.
const MIN_MATCH: usize = 4;
const MAX_OFFSET: usize = 0xFFFF;

/// Compress `bytes` to the LZ4 block format the game's decompressor reads: a greedy hash match
/// over a 64KiB window, the shape the reference encoder produces. The output is a valid stream
/// for the game, though not the byte-for-byte stream the game's own encoder would have made;
/// any valid stream decodes.
pub fn lz4_compress(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() / 2 + 16);
    // The hash table holds the position of the last 4 bytes that hashed to each slot.
    let mut table = vec![usize::MAX; 1 << 12];
    let hash = |at: usize| {
        let word = u32::from_le_bytes(std::array::from_fn(|k| {
            bytes.get(at + k).copied().unwrap_or(0)
        }));
        (word.wrapping_mul(2654435761) >> 20) as usize & ((1 << 12) - 1)
    };
    // A length of 15 or more takes extension bytes after the token's nibble, ending on one below 255.
    let extend = |out: &mut Vec<u8>, n: usize| {
        if n >= 15 {
            let mut rest = n - 15;
            while rest >= 255 {
                out.push(255);
                rest -= 255;
            }
            out.push(rest as u8);
        }
    };
    // The reference decoder's end rules: no match starts in the last 12 bytes, and the last 5 are literals.
    let match_end = bytes.len().saturating_sub(LAST_LITERALS);
    let mut literals_start = 0usize;
    let mut at = 0usize;
    while at + MATCH_START_LIMIT <= bytes.len() {
        let h = hash(at);
        let candidate = table[h];
        table[h] = at;
        let matches = candidate != usize::MAX
            && at - candidate <= MAX_OFFSET
            && bytes[candidate..candidate + MIN_MATCH] == bytes[at..at + MIN_MATCH];
        if !matches {
            at += 1;
            continue;
        }
        // The pending literals, then this match.
        let literals = at - literals_start;
        let mut matchlen = MIN_MATCH;
        while at + matchlen < match_end && bytes[candidate + matchlen] == bytes[at + matchlen] {
            matchlen += 1;
        }
        let coded = matchlen - MIN_MATCH;
        out.push(((literals.min(15) as u8) << 4) | coded.min(15) as u8);
        extend(&mut out, literals);
        out.extend_from_slice(&bytes[literals_start..at]);
        out.extend_from_slice(&((at - candidate) as u16).to_le_bytes());
        extend(&mut out, coded);
        at += matchlen;
        literals_start = at;
    }
    // The last literals, with no match after them.
    let literals = bytes.len() - literals_start;
    if literals > 0 {
        out.push((literals.min(15) as u8) << 4);
        extend(&mut out, literals);
        out.extend_from_slice(&bytes[literals_start..]);
    }
    out
}

/// The LZ4 block format's end rules: the bytes at the end no match may start in, and that are always literals.
const MATCH_START_LIMIT: usize = 12;
const LAST_LITERALS: usize = 5;

/// The SHA-256 state after the tag key's inner pad block, read from the Xbox build 1.0.2.1.
const TAG_INNER: [u32; 8] = [
    0x4710_EAAA,
    0x037C_CC2C,
    0x6F09_51E4,
    0xF47E_5CAB,
    0x4336_B48A,
    0xD406_CCBD,
    0xFFB0_6142,
    0x3AB1_2B69,
];
/// The SHA-256 state after the tag key's outer pad block, read from the Xbox build 1.0.2.1.
const TAG_OUTER: [u32; 8] = [
    0x249F_1D72,
    0x38AF_7FB4,
    0xFB75_1A8B,
    0x18CC_9974,
    0x1983_CA88,
    0x9600_194A,
    0x1F42_3665,
    0x81B1_7751,
];

/// SHA-256 carried on from `state`, which has already absorbed one 64-byte block, over `message`.
fn sha256_resume(mut state: [u32; 8], message: &[u8]) -> [u8; 32] {
    use sha2::digest::generic_array::GenericArray;
    let bits = (64 + message.len() as u64) * 8;
    let mut padded = message.to_vec();
    padded.push(0x80);
    padded.resize((padded.len() + 8).next_multiple_of(64) - 8, 0);
    padded.extend_from_slice(&bits.to_be_bytes());
    let blocks: Vec<_> = (padded.as_chunks::<64>().0.iter())
        .map(|block| GenericArray::clone_from_slice(block))
        .collect();
    sha2::compress256(&mut state, &blocks);
    let mut digest = [0u8; 32];
    for (out, word) in digest.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *out = word.to_be_bytes();
    }
    digest
}

/// The 32-byte tag a story save's file `0` ends with: the HMAC-SHA-256 of the bytes before it.
pub fn save_tag(covered: &[u8]) -> [u8; MAC] {
    sha256_resume(TAG_OUTER, &sha256_resume(TAG_INNER, covered))
}
