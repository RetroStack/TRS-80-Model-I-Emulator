//! WAV: audio in, audio out, and the detector that turns a real recording into pulses.
//!
//! **Read liberally, write narrowly.** Anything Audacity can export is accepted —
//! 8/16/24/32-bit integer, 32- and 64-bit IEEE float, A-law and mu-law,
//! `WAVE_FORMAT_EXTENSIBLE`, mono or stereo, any rate, chunks in any order. Output is 8-bit unsigned mono at 11025 Hz in a single
//! data chunk, because that is the one shape xtrs's reader accepts.
//!
//! # Detecting pulses in a real recording
//!
//! The ROM's data window opens ~744 us after a clock pulse and closes ~1739 us after
//! it, and the reader re-arms only ~146 us before the next clock. So a spurious pulse
//! anywhere in the middle of a cell reads as a `1`, and one near the end is mistaken
//! for the next clock and desynchronises everything after it. **It is far worse to
//! invent a pulse than to miss one**, and every choice below follows from that.
//!
//! 1. Fast-attack, slow-decay peak followers give the midpoint. A tape is AC-coupled
//!    and its level drifts, so the 0.46 V rest of the schematic maps to nothing in
//!    particular on a recording; this is what a hardware comparator with AGC does,
//!    and it hands over the amplitude for free. A 255-byte leader is 2,040 evenly
//!    spaced pulses over four seconds, which is a great deal of time to converge in.
//! 2. Squelch below a twentieth of the running maximum. Without it, the silence
//!    between records generates noise-triggered pulses — the single most common way a
//!    real-tape decode fails.
//! 3. A Schmitt trigger, with the crossing **linearly interpolated**. At 11025 Hz one
//!    sample is 90.7 us, which is 45% of a half-pulse; rounding to the sample grid
//!    throws away real timing.
//! 4. A 400 us refractory period after each pulse. The writer makes three edges per
//!    pulse and a differentiating tape channel reproduces all of them plus ringing;
//!    400 us is comfortably past the 256 us pulse and comfortably short of the 744 us
//!    window.
//! 5. Polarity is detected, because decks and sound cards invert unpredictably.
//!
//! Speed is deliberately *not* corrected. The raw timeline is handed to the machine
//! so that a marginal tape fails in the emulator exactly as it would on real
//! hardware, which is the whole point of having an emulator.

use crate::pulse::{Geometry, Pulses};
use crate::{TapeError, CPU_HZ, LEVEL_MV};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Ignore further crossings for this long after a pulse, in microseconds.
const REFRACTORY_US: u64 = 400;
/// Sample rate written out, matching what xtrs expects.
pub const WRITE_RATE: u32 = 11_025;

/// What the WAV reader refuses with: a [`TapeError`], so a `.wav` refused is a tape refused,
/// one flat type for all three containers as `trs80-disk`'s `ImageError` is. The name stays so
/// the old path still compiles.
pub type WavError = TapeError;

/// A WAV format code's name, for a message: `17` means nothing to anyone.
pub(crate) fn format_name(format: u16) -> String {
    match format {
        1 => "PCM".to_string(),
        2 => "MS ADPCM".to_string(),
        3 => "float".to_string(),
        6 => "A-law".to_string(),
        7 => "µ-law".to_string(),
        17 => "IMA ADPCM".to_string(),
        0x55 => "MP3".to_string(),
        n => format!("format {n}"),
    }
}

/// Decoded audio, normalised to mono `i16`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Audio {
    pub rate: u32,
    pub samples: Vec<i16>,
}

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// Parse a RIFF/WAVE file into mono `i16` samples.
pub fn parse(bytes: &[u8]) -> Result<Audio, TapeError> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(TapeError::NotRiff);
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None; // format, channels, rate, bits
    let mut data: Option<&[u8]> = None;

    let mut i = 12usize;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let size = u32le(bytes, i + 4) as usize;
        let body_start = i + 8;
        let body_end = body_start.saturating_add(size).min(bytes.len());
        match id {
            b"fmt " if size < 16 => return Err(TapeError::ShortFormatChunk(size as u32)),
            b"fmt " => {
                // `size` is what the header claims; `body_end` is what is actually
                // there. Only the latter can be indexed — a chunk that runs off the
                // end of the file is truncated, not a panic.
                if body_end - body_start < 16 {
                    return Err(TapeError::WavTruncated { at: i });
                }
                let mut format = u16le(bytes, body_start);
                let channels = u16le(bytes, body_start + 2);
                let rate = u32le(bytes, body_start + 4);
                let bits = u16le(bytes, body_start + 14);
                // WAVE_FORMAT_EXTENSIBLE hides the real format in the GUID's first
                // two bytes.
                if format == 0xFFFE && size >= 40 {
                    if body_end - body_start < 26 {
                        return Err(TapeError::WavTruncated { at: i });
                    }
                    format = u16le(bytes, body_start + 24);
                }
                fmt = Some((format, channels, rate, bits));
            }
            b"data" => data = Some(&bytes[body_start..body_end]),
            _ => {}
        }
        // Chunks are word-aligned, so an odd size carries a pad byte. Checked, because on
        // a 32-bit build a size near 4 GiB wrapped the sum back to this chunk and the walk
        // never ended; a chunk that runs past the end of the file ends it.
        match body_start
            .checked_add(size)
            .and_then(|n| n.checked_add(size & 1))
        {
            Some(next) if next < bytes.len() => i = next,
            _ => break,
        }
    }

    let (format, channels, rate, bits) = fmt.ok_or(TapeError::NoFormatChunk)?;
    let data = data.ok_or(TapeError::NoDataChunk)?;
    let channels = channels.max(1) as usize;

    let frame = (bits as usize / 8) * channels;
    if frame == 0 {
        return Err(TapeError::Unsupported { bits, format });
    }
    let n = data.len() / frame;
    let mut samples = Vec::with_capacity(n);

    for k in 0..n {
        let off = k * frame; // take channel 0; a stereo tape rip is the same signal
        let v: i32 = match (format, bits) {
            (1, 8) => (data[off] as i32 - 128) << 8, // 8-bit WAV is unsigned
            (1, 16) => i16::from_le_bytes([data[off], data[off + 1]]) as i32,
            (1, 24) => {
                let x =
                    (data[off] as i32) | (data[off + 1] as i32) << 8 | (data[off + 2] as i32) << 16;
                // sign-extend 24 -> 32, then drop to 16
                ((x << 8) >> 8) >> 8
            }
            (1, 32) => u32le(data, off) as i32 >> 16,
            (3, 32) => {
                let f =
                    f32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]);
                (f * 32767.0) as i32
            }
            (3, 64) => {
                let mut b = [0u8; 8];
                b.copy_from_slice(&data[off..off + 8]);
                (f64::from_le_bytes(b) * 32767.0) as i32
            }
            (6, 8) => i32::from(alaw(data[off])),
            (7, 8) => i32::from(ulaw(data[off])),
            _ => return Err(TapeError::Unsupported { bits, format }),
        };
        samples.push(v.clamp(i16::MIN as i32, i16::MAX as i32) as i16);
    }

    Ok(Audio { rate, samples })
}

/// A G.711 A-law byte as a 16-bit sample, as the reference decoder gives it.
fn alaw(byte: u8) -> i16 {
    let a = byte ^ 0x55;
    let segment = (a & 0x70) >> 4;
    let mut t = i32::from(a & 0x0F) << 4;
    t += match segment {
        0 => 8,
        _ => 0x108,
    };
    if segment > 1 {
        t <<= segment - 1;
    }
    (if a & 0x80 != 0 { t } else { -t }) as i16
}

/// A G.711 mu-law byte as a 16-bit sample, as the reference decoder gives it.
fn ulaw(byte: u8) -> i16 {
    let u = !byte;
    let t = ((i32::from(u & 0x0F) << 3) + 0x84) << ((u & 0x70) >> 4);
    (if u & 0x80 != 0 { 0x84 - t } else { t - 0x84 }) as i16
}

/// Detect pulses in one polarity. `invert` flips the signal first.
fn detect(a: &Audio, invert: bool) -> Vec<u64> {
    let rate = a.rate.max(1) as u64;
    // Peak-follower time constant of roughly 100 ms, as a shift.
    let decay = (rate / 10).max(16).ilog2().clamp(4, 14);
    let refractory_samples = (REFRACTORY_US * rate / 1_000_000).max(1) as i64;

    let mut pmax: i32 = 0;
    let mut pmin: i32 = 0;
    let mut amp_max: i32 = 1;
    let mut armed = false;
    let mut last: i64 = i64::MIN / 2;
    let mut prev: i32 = 0;
    let mut out = Vec::new();

    for (i, &raw) in a.samples.iter().enumerate() {
        let s = if invert { -(raw as i32) } else { raw as i32 };

        if s > pmax {
            pmax = s;
        } else {
            pmax -= (pmax - s) >> decay;
        }
        if s < pmin {
            pmin = s;
        } else {
            pmin += (s - pmin) >> decay;
        }
        let amp = (pmax - pmin).max(1);
        if amp > amp_max {
            amp_max = amp;
        } else {
            amp_max -= (amp_max - amp) >> (decay + 2);
        }

        let mid = (pmax + pmin) / 2;
        let hys = (amp / 8).max(1);
        // Squelch: below a twentieth of the loudest passage there is no signal, only
        // tape hiss, and hiss crossing a midpoint is exactly what invents pulses.
        let live = amp * 20 > amp_max;

        if live && s > mid + hys {
            armed = true;
        } else if live && armed && s < mid - hys {
            let i = i as i64;
            if i - last >= refractory_samples {
                // The pulse instant is the falling crossing of the midpoint, linearly
                // interpolated between this sample and the last.
                let num = (prev - mid).max(0) as i64;
                let den = (prev - s).max(1) as i64;
                let frac = num * 1000 / den; // thousandths of a sample
                let pos_millis = (i - 1) * 1000 + frac;
                out.push((pos_millis as u64 * CPU_HZ) / (rate * 1000));
                last = i;
            }
            armed = false;
        }
        prev = s;
    }
    out
}

/// How tightly a pulse train's intervals cluster, used to pick a polarity.
///
/// A well-detected tape has intervals in at most two groups: whole cells and half
/// cells. The wrong polarity, or a signal mangled by asymmetric clipping, smears
/// them.
fn clustering(pulses: &[u64]) -> usize {
    if pulses.len() < 8 {
        return 0;
    }
    let mut gaps: Vec<u64> = pulses.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_unstable();
    let median = gaps[gaps.len() / 2].max(1);
    gaps.iter()
        .filter(|&&g| {
            let near_full = g * 100 > median * 85 && g * 100 < median * 115;
            let near_half = g * 200 > median * 85 && g * 200 < median * 115;
            near_full || near_half
        })
        .count()
}

/// Turn a WAV recording into a playable tape.
///
/// Both polarities are tried and the more coherent one kept, because decks and sound
/// cards invert unpredictably and asymmetric clipping makes the choice matter.
pub fn wav_to_pulses(bytes: &[u8]) -> Result<Pulses, TapeError> {
    let audio = parse(bytes)?;
    let normal = detect(&audio, false);
    let inverted = detect(&audio, true);
    let pulses = if clustering(&inverted) > clustering(&normal) {
        inverted
    } else {
        normal
    };
    Ok(Pulses::new(pulses))
}

/// Render a tape as an 8-bit unsigned mono WAV at 11025 Hz.
///
/// Levels come from the machine's own DAC voltages, scaled linearly: rest 0.46 V
/// becomes 138, the 0.85 V excursion becomes 255, and 0 V becomes 0. xtrs writes 127
/// for rest rather than 138; either decodes correctly here, because the reader
/// normalises with AGC rather than trusting absolute levels.
pub fn pulses_to_wav(p: &Pulses, g: Geometry) -> Result<Vec<u8>, TapeError> {
    let rate = WRITE_RATE as u64;
    let level = |mv: i16| -> u8 { (mv as i32 * 255 / LEVEL_MV[1] as i32).clamp(0, 255) as u8 };
    let rest = level(LEVEL_MV[0]);
    let high = level(LEVEL_MV[1]);
    let low = level(LEVEL_MV[2]);

    let half = g.pulse_width / 2;
    // Counted before anything is allocated: a `.wav` counts its samples in 32 bits, and a
    // tape a hundred long records long asked for gigabytes and then wrote a length cut to
    // fit the header.
    let samples = p
        .end()
        .checked_add(g.cell_zero * 4)
        .and_then(|cycles| cycles.checked_mul(rate))
        .map(|n| n / CPU_HZ + 1)
        .ok_or(TapeError::Overflow)?;
    if samples > u64::from(u32::MAX - 44) {
        return Err(TapeError::TooLong { samples });
    }
    let n = samples as usize;
    let mut pcm = alloc::vec![rest; n];

    for &instant in &p.instants {
        // The excursion straddles the recorded instant: level 1 before it, level 2
        // after, mirroring how the ROM writes 1 -> 2 -> 0.
        let s0 = (instant.saturating_sub(half) * rate / CPU_HZ) as usize;
        let s1 = (instant * rate / CPU_HZ) as usize;
        let s2 = ((instant + half) * rate / CPU_HZ) as usize;
        for s in pcm.iter_mut().take(s1.min(n)).skip(s0) {
            *s = high;
        }
        for s in pcm.iter_mut().take(s2.min(n)).skip(s1) {
            *s = low;
        }
    }

    let data_len = pcm.len() as u32;
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&(rate as u32).to_le_bytes());
    out.extend_from_slice(&(rate as u32).to_le_bytes()); // byte rate = rate * 1 * 1
    out.extend_from_slice(&1u16.to_le_bytes()); // block align
    out.extend_from_slice(&8u16.to_le_bytes()); // bits
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(&pcm);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `.wav` refusal is a tape refusal, one flat type as the disk crate's `ImageError` is,
    /// and every message reads as it did when the WAV reader had an error type of its own.
    #[test]
    fn a_wav_refusal_is_a_tape_error_that_says_what_it_said() {
        let said = |e: TapeError| e.to_string();
        assert_eq!(said(TapeError::NotRiff), "not a RIFF/WAVE file");
        assert_eq!(
            said(TapeError::NoFormatChunk),
            "the WAV file has no fmt chunk"
        );
        assert_eq!(
            said(TapeError::ShortFormatChunk(8)),
            "the WAV file's fmt chunk is 8 bytes, too short to describe its samples (it needs 16)"
        );
        assert_eq!(
            said(TapeError::NoDataChunk),
            "the WAV file has no data chunk"
        );
        assert_eq!(
            said(TapeError::Unsupported {
                bits: 4,
                format: 17
            }),
            "the WAV file is 4-bit IMA ADPCM, which cannot be read; 8-, 16-, 24- or 32-bit \
             PCM, 32- or 64-bit float, and 8-bit A-law or µ-law can"
        );
        assert_eq!(
            said(TapeError::WavTruncated { at: 12 }),
            "the WAV file ends partway through a chunk at byte 12"
        );
    }

    /// A WAV error says it is about a WAV file, names the encoding it could not read and says
    /// what it reads, and a fmt chunk too short to describe the samples is not reported as
    /// missing. They said `no fmt chunk`, `format 17`, and `truncated WAV` with no place.
    #[test]
    fn a_wav_error_says_what_and_where() {
        let mut wav = b"RIFF\x00\x00\x00\x00WAVEfmt \x08\x00\x00\x00".to_vec();
        wav.extend_from_slice(&[0; 8]);
        assert_eq!(parse(&wav), Err(TapeError::ShortFormatChunk(8)));
        assert_eq!(
            TapeError::NoFormatChunk.to_string(),
            "the WAV file has no fmt chunk"
        );
        let said = TapeError::Unsupported {
            bits: 4,
            format: 17,
        }
        .to_string();
        assert!(said.contains("4-bit IMA ADPCM"), "{said}");
        assert!(
            said.contains("32-bit PCM") && said.contains("A-law"),
            "{said}"
        );
        assert_eq!(
            TapeError::WavTruncated { at: 12 }.to_string(),
            "the WAV file ends partway through a chunk at byte 12"
        );
    }
    use crate::pulse::{decode, encode_bytes};
    use alloc::vec;

    /// A tape too long for a `.wav` is refused before anything is allocated. A hundred of a
    /// `.cpt`'s longest records asked for gigabytes, and wrote a length cut to 32 bits.
    #[test]
    fn a_tape_too_long_for_a_wav_is_refused_at_once() {
        let far = Pulses::new(vec![100 * u64::from(u32::MAX) * CPU_HZ / 1_000_000]);
        assert!(matches!(
            pulses_to_wav(&far, Geometry::BAUD_500),
            Err(TapeError::TooLong { .. })
        ));
    }

    const PAYLOAD: [u8; 8] = [0x00, 0xA5, 0xD3, 0xD3, 0xD3, b'A', 0x5A, 0xFF];

    /// A chunk whose size runs to the end of the address space ends the walk, rather than
    /// bringing it back round.
    ///
    /// The next chunk's offset was `start + size + pad` in `usize`, which on a 32-bit build
    /// (the Android app ships armeabi-v7a and x86) wraps: a size of FFFFFFF8 brought the
    /// walk back to the same chunk, and a 20-byte file hung the machine thread for good.
    /// A 64-bit build cannot wrap, so CI runs this crate's tests on i686 as well.
    #[test]
    fn a_chunk_as_long_as_the_address_space_ends_the_walk() {
        let mut wav = b"RIFF\x00\x00\x00\x00WAVEJUNK".to_vec();
        wav.extend_from_slice(&0xFFFF_FFF8u32.to_le_bytes());
        assert_eq!(parse(&wav), Err(TapeError::NoFormatChunk));
        // Odd, so the pad byte is what would wrap.
        let mut wav = b"RIFF\x00\x00\x00\x00WAVEJUNK".to_vec();
        wav.extend_from_slice(&0xFFFF_FFF7u32.to_le_bytes());
        assert_eq!(parse(&wav), Err(TapeError::NoFormatChunk));
    }

    fn leader_and_payload() -> Vec<u8> {
        let mut v = vec![0u8; 64];
        v.extend_from_slice(&PAYLOAD);
        v
    }

    #[test]
    fn a_tape_round_trips_through_wav() {
        let g = Geometry::BAUD_500;
        let bytes = leader_and_payload();
        let p = encode_bytes(&bytes, &g, 20_000);
        let wav = pulses_to_wav(&p, g).unwrap();
        let back = wav_to_pulses(&wav).unwrap();
        let (bits, report) = decode(&back, g);
        assert!(report.dropouts.is_empty(), "{report:?}");
        let recovered = bits.to_bytes();
        // Alignment is recovered from the sync byte, as the ROM does.
        let start = bits.find_sync(0).unwrap() - 8;
        assert_eq!(&bits.to_bytes_from(start)[..7], &PAYLOAD[1..8]);
        assert!(!recovered.is_empty());
    }

    /// The reader must accept what a person actually exports from an editor.
    #[test]
    fn sixteen_bit_and_stereo_are_accepted() {
        let mono8 = pulses_to_wav(
            &encode_bytes(&leader_and_payload(), &Geometry::BAUD_500, 20_000),
            Geometry::BAUD_500,
        )
        .unwrap();
        let a = parse(&mono8).unwrap();

        // Re-encode the same signal as 16-bit stereo and check it decodes the same.
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        let data_len = (a.samples.len() * 4) as u32;
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes()); // stereo
        out.extend_from_slice(&a.rate.to_le_bytes());
        out.extend_from_slice(&(a.rate * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in &a.samples {
            out.extend_from_slice(&s.to_le_bytes());
            out.extend_from_slice(&s.to_le_bytes());
        }

        let stereo = parse(&out).unwrap();
        assert_eq!(stereo.samples.len(), a.samples.len());
        let p = wav_to_pulses(&out).unwrap();
        let (bits, _) = decode(&p, Geometry::BAUD_500);
        let start = bits.find_sync(0).unwrap() - 8;
        assert_eq!(&bits.to_bytes_from(start)[..7], &PAYLOAD[1..8]);
    }

    /// A mono WAV of `format` and `bits`, the samples already encoded.
    fn mono(rate: u32, format: u16, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&format.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * u32::from(bits / 8)).to_le_bytes());
        out.extend_from_slice(&(bits / 8).to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    /// G.711 mu-law, as the reference encoder writes it.
    fn ulaw_of(s: i16) -> u8 {
        let mut x = i32::from(s);
        let sign = if x < 0 {
            x = -x;
            0x80
        } else {
            0
        };
        x = x.min(32635) + 0x84;
        let exponent = (0..8).rev().find(|e| x & (1 << (e + 7)) != 0).unwrap_or(0);
        let mantissa = (x >> (exponent + 3)) & 0x0F;
        !(sign | (exponent << 4) | mantissa) as u8
    }

    /// G.711 A-law, as the reference encoder writes it.
    fn alaw_of(s: i16) -> u8 {
        let mut x = i32::from(s) >> 3;
        let mask = if x >= 0 {
            0xD5
        } else {
            x = -x - 1;
            0x55
        };
        let ends = [0x1F, 0x3F, 0x7F, 0xFF, 0x1FF, 0x3FF, 0x7FF, 0xFFF];
        let Some(seg) = ends.iter().position(|&end| x <= end) else {
            return 0x7F ^ mask;
        };
        let quant = if seg < 2 {
            (x >> 1) & 0x0F
        } else {
            (x >> seg) & 0x0F
        };
        (((seg as i32) << 4) | quant) as u8 ^ mask
    }

    /// The other formats Audacity exports: 64-bit float, A-law and mu-law. All three were
    /// refused as unsupported, though the module promised anything Audacity can export.
    #[test]
    fn sixty_four_bit_float_and_g711_are_accepted() {
        let mono8 = pulses_to_wav(
            &encode_bytes(&leader_and_payload(), &Geometry::BAUD_500, 20_000),
            Geometry::BAUD_500,
        )
        .unwrap();
        let a = parse(&mono8).unwrap();
        let want = wav_to_pulses(&mono8).unwrap();

        let f64s: Vec<u8> = a
            .samples
            .iter()
            .flat_map(|&s| (f64::from(s) / 32767.0).to_le_bytes())
            .collect();
        let ulaw: Vec<u8> = a.samples.iter().map(|&s| ulaw_of(s)).collect();
        let alaw: Vec<u8> = a.samples.iter().map(|&s| alaw_of(s)).collect();
        for (name, file) in [
            ("64-bit float", mono(a.rate, 3, 64, &f64s)),
            ("mu-law", mono(a.rate, 7, 8, &ulaw)),
            ("A-law", mono(a.rate, 6, 8, &alaw)),
        ] {
            let p = wav_to_pulses(&file).unwrap_or_else(|e| panic!("{name}: {e}"));
            let (bits, _) = decode(&p, Geometry::BAUD_500);
            let start = bits.find_sync(0).unwrap() - 8;
            assert_eq!(&bits.to_bytes_from(start)[..7], &PAYLOAD[1..8], "{name}");
            assert_eq!(p.len(), want.len(), "{name}: not the same pulses");
        }
    }

    #[test]
    fn a_file_that_is_not_a_wav_is_an_error_not_a_panic() {
        assert_eq!(parse(b"nope").unwrap_err(), TapeError::NotRiff);
        assert_eq!(parse(&[]).unwrap_err(), TapeError::NotRiff);
    }

    /// A `RIFF` header followed by a `fmt ` chunk whose declared size is a promise the
    /// file does not keep. The two tests above never reach the chunk loop — they are
    /// stopped by the `len() < 12` check — so this is the case that was unguarded.
    #[test]
    fn a_truncated_file_is_not_a_panic() {
        // "RIFF" + size + "WAVE" + "fmt " + declared size, and then nothing.
        let mut header = Vec::new();
        header.extend_from_slice(b"RIFF");
        header.extend_from_slice(&0u32.to_le_bytes());
        header.extend_from_slice(b"WAVE");
        header.extend_from_slice(b"fmt ");
        header.extend_from_slice(&16u32.to_le_bytes());
        assert_eq!(header.len(), 20);
        assert!(matches!(
            parse(&header).unwrap_err(),
            TapeError::WavTruncated { .. }
        ));

        // Every length from the bare header up to one byte short of a whole fmt body.
        for n in 20..36 {
            let mut f = header.clone();
            f.resize(n, 0);
            assert!(
                matches!(parse(&f).unwrap_err(), TapeError::WavTruncated { .. }),
                "len {n}"
            );
        }

        // WAVE_FORMAT_EXTENSIBLE reads 10 bytes further in, so it has its own window.
        let mut ext = Vec::new();
        ext.extend_from_slice(b"RIFF");
        ext.extend_from_slice(&0u32.to_le_bytes());
        ext.extend_from_slice(b"WAVE");
        ext.extend_from_slice(b"fmt ");
        ext.extend_from_slice(&40u32.to_le_bytes());
        ext.extend_from_slice(&0xFFFEu16.to_le_bytes());
        ext.resize(36, 0);
        assert!(matches!(
            parse(&ext).unwrap_err(),
            TapeError::WavTruncated { .. }
        ));
        for n in 36..46 {
            let mut f = ext.clone();
            f.resize(n, 0);
            assert!(
                matches!(parse(&f).unwrap_err(), TapeError::WavTruncated { .. }),
                "ext len {n}"
            );
        }

        // Not only short files. `size` is never reconciled with what actually remains,
        // so a complete file whose tail happens to look like a chunk header hits the
        // same read. Built by hand rather than from `pulses_to_wav`, so the chunk the
        // loop lands on does not depend on that writer's padding.
        let mut whole = Vec::new();
        whole.extend_from_slice(b"RIFF");
        whole.extend_from_slice(&38u32.to_le_bytes());
        whole.extend_from_slice(b"WAVE");
        whole.extend_from_slice(b"fmt ");
        whole.extend_from_slice(&16u32.to_le_bytes());
        whole.extend_from_slice(&1u16.to_le_bytes()); // PCM
        whole.extend_from_slice(&1u16.to_le_bytes()); // mono
        whole.extend_from_slice(&11_025u32.to_le_bytes());
        whole.extend_from_slice(&22_050u32.to_le_bytes());
        whole.extend_from_slice(&2u16.to_le_bytes());
        whole.extend_from_slice(&16u16.to_le_bytes());
        whole.extend_from_slice(b"data");
        whole.extend_from_slice(&2u32.to_le_bytes());
        whole.extend_from_slice(&0i16.to_le_bytes());
        assert_eq!(whole.len(), 46);
        assert!(parse(&whole).is_ok(), "the base file must be valid");

        whole.extend_from_slice(b"fmt ");
        whole.extend_from_slice(&16u32.to_le_bytes());
        assert!(matches!(
            parse(&whole).unwrap_err(),
            TapeError::WavTruncated { .. }
        ));
    }

    /// Degrade a recording the way a thirty-year-old tape and a cheap sound card do,
    /// and require the bytes back unchanged.
    #[test]
    fn a_degraded_recording_still_decodes() {
        let g = Geometry::BAUD_500;
        let bytes = leader_and_payload();
        let p = encode_bytes(&bytes, &g, 20_000);
        let wav = pulses_to_wav(&p, g).unwrap();
        let audio = parse(&wav).unwrap();

        let mut noisy = Vec::with_capacity(audio.samples.len());
        let mut rng: u32 = 0x1234_5678;
        for (i, &s) in audio.samples.iter().enumerate() {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = ((rng >> 20) as i32 - 2048) / 2; // about +-1000, ~3% of scale
                                                         // A slow level drift, and an overall DC offset: both are what an
                                                         // AC-coupled deck with worn heads produces.
            let drift = 24_000 + ((i as i32 / 200) % 60) * 100;
            let v = (s as i32 - 128 * 256) * drift / 32_768 + noise + 3_000;
            noisy.push(v.clamp(-32_000, 32_000) as i16);
        }

        // Repackage as 16-bit mono and decode.
        let mut out = Vec::new();
        let data_len = (noisy.len() * 2) as u32;
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&audio.rate.to_le_bytes());
        out.extend_from_slice(&(audio.rate * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for s in &noisy {
            out.extend_from_slice(&s.to_le_bytes());
        }

        let p2 = wav_to_pulses(&out).unwrap();
        let (bits, _) = decode(&p2, g);
        let start = bits
            .find_sync(0)
            .expect("the sync byte survives a degraded recording");
        assert_eq!(&bits.to_bytes_from(start)[..6], &PAYLOAD[2..8]);
    }

    /// Inverting the recording must not change what it says.
    #[test]
    fn polarity_inversion_is_handled() {
        let g = Geometry::BAUD_500;
        let wav = pulses_to_wav(&encode_bytes(&leader_and_payload(), &g, 20_000), g).unwrap();
        let audio = parse(&wav).unwrap();

        let mut out = Vec::new();
        let data_len = audio.samples.len() as u32;
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&audio.rate.to_le_bytes());
        out.extend_from_slice(&audio.rate.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for &s in &audio.samples {
            // Flip about the 8-bit midpoint.
            out.push((255 - ((s as i32 >> 8) + 128).clamp(0, 255)) as u8);
        }

        let p = wav_to_pulses(&out).unwrap();
        let (bits, _) = decode(&p, g);
        let start = bits
            .find_sync(0)
            .expect("sync found in an inverted recording");
        assert_eq!(&bits.to_bytes_from(start)[..6], &PAYLOAD[2..8]);
    }
}
