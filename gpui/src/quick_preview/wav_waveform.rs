//! Dormant pure waveform projection for one very narrow RIFF/WAVE layout.
//! Accepts only a 16-byte PCM format chunk followed by one final data chunk.
//! This is not a general RIFF parser, PCM export, or an audio playback path.
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "linux")]
pub mod checked;

/// Total input limit, including the fixed header. A future checked caller
/// should apply this limit before acquiring the payload, not just in here.
pub const MAX_WAV_BYTES: usize = 8 * 1024 * 1024;
const MAX_BUCKETS: usize = 128;
const HEADER: usize = 44;
const CANCEL_FRAMES: usize = 8192;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WaveError {
    /// Not in the accepted exact profile; may still be a valid WAV variant.
    Unsupported,
    /// Inconsistent fixed-header fields or a truncated recognized envelope.
    Malformed,
    Limit,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Envelope {
    pub min: i16,
    pub max: i16,
}

const UNMEASURED: Envelope = Envelope {
    min: i16::MAX,
    max: i16::MIN,
};

impl Envelope {
    fn observe(&mut self, sample: i16) {
        self.min = self.min.min(sample);
        self.max = self.max.max(sample);
    }
}

/// A bounded static display summary. No input bytes, file identity,
/// reading capability, or stream/samples API is kept in this value.
#[derive(Debug, Eq, PartialEq)]
pub struct Waveform {
    sample_rate_hz: u32,
    frames: u32,
    channels: u8,
    bins: u8,
    envelopes: [[Envelope; MAX_BUCKETS]; 2],
}

impl Waveform {
    /// Together with the frame count, the exact duration is frames / rate.
    pub fn sample_rate_hz(&self) -> u32 {
        self.sample_rate_hz
    }

    pub fn frames(&self) -> u32 {
        self.frames
    }

    pub fn channels(&self) -> u8 {
        self.channels
    }

    /// Channels are never combined. A bucket contains the signed observed
    /// min/max over its partition of the frames, not sampled or scaled points.
    pub fn channel_envelope(&self, channel: usize) -> Option<&[Envelope]> {
        (channel < usize::from(self.channels))
            .then(|| &self.envelopes[channel][..usize::from(self.bins)])
    }
}

struct Pcm<'a> {
    payload: &'a [u8],
    rate: u32,
    channels: u8,
    frame_bytes: usize,
}

fn canonical_pcm(bytes: &[u8]) -> Result<Pcm<'_>, WaveError> {
    use WaveError::{Malformed, Unsupported};
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err(Unsupported);
    }
    let prefix = bytes.first_chunk::<12>().ok_or(Malformed)?;
    let outer_len = u64::from(u32::from_le_bytes([
        prefix[4], prefix[5], prefix[6], prefix[7],
    ]));
    if outer_len + 8 != bytes.len() as u64 {
        return Err(Malformed);
    }
    let Some(chunks) = bytes.get(12..20) else {
        return Err(Malformed);
    };
    if chunks != b"fmt \x10\0\0\0" {
        // No generic chunk walking, nested chunks, or format extensions.
        return Err(Unsupported);
    }
    let header = bytes.first_chunk::<HEADER>().ok_or(Malformed)?;
    if &header[36..40] != b"data" {
        return Err(Unsupported);
    }

    let format_tag = u16::from_le_bytes([header[20], header[21]]);
    let channels = u16::from_le_bytes([header[22], header[23]]);
    let rate = u32::from_le_bytes([header[24], header[25], header[26], header[27]]);
    let bytes_per_second = u32::from_le_bytes([header[28], header[29], header[30], header[31]]);
    let alignment = u16::from_le_bytes([header[32], header[33]]);
    let bits = u16::from_le_bytes([header[34], header[35]]);
    let declared = u32::from_le_bytes([header[40], header[41], header[42], header[43]]);

    if format_tag != 1 || bits != 16 {
        return Err(Unsupported);
    }
    if channels == 0 || rate == 0 {
        return Err(Malformed);
    }
    if !matches!(channels, 1 | 2) || !(8_000..=192_000).contains(&rate) {
        return Err(Unsupported);
    }
    let expected_alignment = channels * 2;
    if alignment != expected_alignment
        || rate.checked_mul(u32::from(expected_alignment)) != Some(bytes_per_second)
        || declared % u32::from(expected_alignment) != 0
    {
        return Err(Malformed);
    }
    let payload = &bytes[HEADER..];
    if u64::from(declared) > payload.len() as u64 {
        return Err(Malformed);
    }
    if declared == 0 || u64::from(declared) < payload.len() as u64 {
        // An empty clip or any tail (even valid metadata or padding in
        // another profile) has no supported waveform here. Never read it.
        return Err(Unsupported);
    }
    Ok(Pcm {
        payload,
        rate,
        channels: channels as u8,
        frame_bytes: usize::from(expected_alignment),
    })
}

/// Validate and project a caller-supplied byte slice without any I/O.
/// Cancellation is cooperative, at least once per 8192 inspected frames.
pub fn project(bytes: &[u8], cancel: &AtomicBool) -> Result<Waveform, WaveError> {
    project_with(bytes, || cancel.load(Ordering::Relaxed))
}

fn project_with(bytes: &[u8], mut cancelled: impl FnMut() -> bool) -> Result<Waveform, WaveError> {
    if cancelled() {
        return Err(WaveError::Cancelled);
    }
    if bytes.len() > MAX_WAV_BYTES {
        return Err(WaveError::Limit);
    }
    let pcm = canonical_pcm(bytes)?;
    let frames = pcm.payload.len() / pcm.frame_bytes;
    let bins = frames.min(MAX_BUCKETS);
    let mut result = Waveform {
        sample_rate_hz: pcm.rate,
        frames: u32::try_from(frames).map_err(|_| WaveError::Limit)?,
        channels: pcm.channels,
        bins: bins as u8,
        envelopes: [[UNMEASURED; MAX_BUCKETS]; 2],
    };

    // Partition in source order using floor(i*frames/bins), half-open. The
    // cap assures i*frames ≤ 128*(8 MiB / 2), even on a 32-bit target. Each
    // partition is nonempty because 1 ≤ bins ≤ frames; no file-sized array.
    for bin in 0..bins {
        let start = (bin * frames / bins) * pcm.frame_bytes;
        let end = ((bin + 1) * frames / bins) * pcm.frame_bytes;
        for block in pcm.payload[start..end].chunks(pcm.frame_bytes * CANCEL_FRAMES) {
            if cancelled() {
                return Err(WaveError::Cancelled);
            }
            for frame in block.chunks_exact(pcm.frame_bytes) {
                result.envelopes[0][bin].observe(i16::from_le_bytes([frame[0], frame[1]]));
                if pcm.channels == 2 {
                    result.envelopes[1][bin].observe(i16::from_le_bytes([frame[2], frame[3]]));
                }
            }
        }
    }
    if cancelled() {
        return Err(WaveError::Cancelled);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(channels: u16, rate: u32, samples: &[i16]) -> Vec<u8> {
        let len = u32::try_from(samples.len() * 2).unwrap();
        let mut out = Vec::with_capacity(44 + len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        out.extend_from_slice(&(channels * 2).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&len.to_le_bytes());
        for sample in samples {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out
    }

    fn waveform(bytes: &[u8]) -> Result<Waveform, WaveError> {
        project(bytes, &AtomicBool::new(false))
    }

    #[test]
    fn very_short_and_quiet_mono_keep_exact_sizes_and_signed_extrema() {
        let out = waveform(&fixture(1, 8_000, &[0, -1, 1, i16::MIN, i16::MAX])).unwrap();
        assert_eq!(
            (out.frames(), out.sample_rate_hz(), out.channels()),
            (5, 8_000, 1)
        );
        assert_eq!(
            out.channel_envelope(0).unwrap(),
            [
                Envelope { min: 0, max: 0 },
                Envelope { min: -1, max: -1 },
                Envelope { min: 1, max: 1 },
                Envelope {
                    min: i16::MIN,
                    max: i16::MIN
                },
                Envelope {
                    min: i16::MAX,
                    max: i16::MAX
                },
            ]
        );
        assert_eq!(out.channel_envelope(1), None);
    }

    #[test]
    fn floor_partition_keeps_the_final_frame_and_every_uneven_boundary() {
        let samples = (0..130).collect::<Vec<i16>>();
        let out = waveform(&fixture(1, 48_000, &samples)).unwrap();
        let bins = out.channel_envelope(0).unwrap();
        assert_eq!(bins.len(), 128);
        assert_eq!(bins[0], Envelope { min: 0, max: 0 });
        assert_eq!(bins[62], Envelope { min: 62, max: 62 });
        assert_eq!(bins[63], Envelope { min: 63, max: 64 });
        assert_eq!(bins[64], Envelope { min: 65, max: 65 });
        assert_eq!(bins[126], Envelope { min: 127, max: 127 });
        assert_eq!(bins[127], Envelope { min: 128, max: 129 });
    }

    #[test]
    fn phase_opposed_stereo_does_not_cancel_or_interleave_channels() {
        let out = waveform(&fixture(2, 192_000, &[1200, -1200, -20, 20, 0, 17])).unwrap();
        assert_eq!(
            (out.frames(), out.sample_rate_hz(), out.channels()),
            (3, 192_000, 2)
        );
        assert_eq!(
            out.channel_envelope(0).unwrap(),
            [
                Envelope {
                    min: 1200,
                    max: 1200
                },
                Envelope { min: -20, max: -20 },
                Envelope { min: 0, max: 0 },
            ]
        );
        assert_eq!(
            out.channel_envelope(1).unwrap(),
            [
                Envelope {
                    min: -1200,
                    max: -1200
                },
                Envelope { min: 20, max: 20 },
                Envelope { min: 17, max: 17 },
            ]
        );
        assert_eq!(out.channel_envelope(2), None);
    }

    #[test]
    fn known_out_of_profile_cases_never_become_pcm() {
        let original = fixture(1, 48_000, &[1]);
        for change in [
            (0, b"RF64".as_slice()),
            (0, b"RIFX"),
            (8, b"ACON"),
            (12, b"LIST"),
            (16, b"\x12\0\0\0"),
            (20, b"\x03\0"),
            (20, b"\xfe\xff"),
            (34, b"\x18\0"),
            (36, b"fact"),
        ] {
            let mut bytes = original.clone();
            bytes[change.0..change.0 + change.1.len()].copy_from_slice(change.1);
            assert_eq!(waveform(&bytes), Err(WaveError::Unsupported), "{change:?}");
        }
        assert_eq!(
            waveform(&fixture(3, 48_000, &[1, 2, 3])),
            Err(WaveError::Unsupported)
        );
        assert_eq!(
            waveform(&fixture(1, 7_999, &[1])),
            Err(WaveError::Unsupported)
        );
        assert_eq!(
            waveform(&fixture(1, 192_001, &[1])),
            Err(WaveError::Unsupported)
        );
        assert_eq!(
            waveform(&fixture(1, 48_000, &[])),
            Err(WaveError::Unsupported)
        );
        let mut trailing = original;
        trailing.extend_from_slice(b"LIST\0\0\0\0");
        let size = (trailing.len() as u32) - 8;
        trailing[4..8].copy_from_slice(&size.to_le_bytes());
        assert_eq!(waveform(&trailing), Err(WaveError::Unsupported));
    }

    #[test]
    fn malformed_recognized_profile_refuses_bad_alignment_sizes_and_rate() {
        let original = fixture(2, 48_000, &[1, 2]);
        for change in [
            (4, b"\xff\xff\xff\xff".as_slice()),
            (22, b"\0\0"),
            (24, b"\0\0\0\0"),
            (28, b"\xff\x00\x00\x00"),
            (32, b"\x02\0"),
            (40, b"\x03\0\0\0"),
            (40, b"\x08\0\0\0"),
        ] {
            let mut bytes = original.clone();
            bytes[change.0..change.0 + change.1.len()].copy_from_slice(change.1);
            assert_eq!(waveform(&bytes), Err(WaveError::Malformed), "{change:?}");
        }
        assert_eq!(waveform(&original[..43]), Err(WaveError::Malformed));
        let mut unexpected_trailing_byte = original;
        unexpected_trailing_byte.push(0);
        assert_eq!(
            waveform(&unexpected_trailing_byte),
            Err(WaveError::Malformed)
        );
    }

    #[test]
    fn exact_total_cap_silence_and_cancellation_before_mid_and_publication() {
        let exact = fixture(1, 8_000, &vec![0; (MAX_WAV_BYTES - HEADER) / 2]);
        assert_eq!(exact.len(), MAX_WAV_BYTES);
        let silent = waveform(&exact).unwrap();
        assert_eq!(
            silent.channel_envelope(0).unwrap(),
            &[Envelope { min: 0, max: 0 }; 128]
        );
        assert_eq!(
            project(&exact, &AtomicBool::new(true)),
            Err(WaveError::Cancelled)
        );
        let mut checks = 0;
        assert_eq!(
            project_with(&exact, || {
                checks += 1;
                checks == 3
            }),
            Err(WaveError::Cancelled)
        );
        assert_eq!(checks, 3);
        let tiny = fixture(1, 8_000, &[1]);
        checks = 0;
        assert_eq!(
            project_with(&tiny, || {
                checks += 1;
                checks == 3
            }),
            Err(WaveError::Cancelled)
        ); // after preparing its only bucket
        let mut over = exact;
        over.push(0);
        assert_eq!(waveform(&over), Err(WaveError::Limit));
    }
}
