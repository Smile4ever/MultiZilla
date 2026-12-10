//! Voice messages: a WebM/Opus recording (what the WebView's MediaRecorder makes) as Ogg/Opus,
//! which Telegram and Discord expect, and Telegram's packed waveforms.

use std::path::Path;

/// Reads an EBML variable-length number; `keep_marker` for element ids.
fn vint(b: &[u8], pos: &mut usize, keep_marker: bool) -> Option<u64> {
    let first = *b.get(*pos)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || *pos + len > b.len() {
        return None;
    }
    let mut v: u64 = if keep_marker { first as u64 } else { (first as u64) & ((1u64 << (8 - len)) - 1) };
    for i in 1..len {
        v = (v << 8) | b[*pos + i] as u64;
    }
    *pos += len;
    // all ones = unknown size (live recordings)
    if !keep_marker && v == (1u64 << (7 * len)) - 1 {
        return Some(u64::MAX);
    }
    Some(v)
}

struct Opus {
    head: Option<Vec<u8>>,
    /// (timestamp in ms, packet)
    packets: Vec<(u64, Vec<u8>)>,
    cluster_time: u64,
}

const SEGMENT: u64 = 0x18538067;
const CLUSTER: u64 = 0x1F43B675;
const TRACKS: u64 = 0x1654AE6B;
const TRACK_ENTRY: u64 = 0xAE;
const CODEC_PRIVATE: u64 = 0x63A2;
const TIMECODE: u64 = 0xE7;
const SIMPLE_BLOCK: u64 = 0xA3;
const BLOCK_GROUP: u64 = 0xA0;
const BLOCK: u64 = 0xA1;

fn walk(b: &[u8], mut pos: usize, end: usize, out: &mut Opus) {
    while pos < end {
        let Some(id) = vint(b, &mut pos, true) else { return };
        let Some(size) = vint(b, &mut pos, false) else { return };
        let body_end = if size == u64::MAX { end } else { (pos + size as usize).min(end) };
        match id {
            SEGMENT | CLUSTER | TRACKS | TRACK_ENTRY | BLOCK_GROUP => {
                walk(b, pos, body_end, out);
                // an element of unknown size runs to the end of its parent
                pos = body_end;
                continue;
            }
            CODEC_PRIVATE => out.head = Some(b[pos..body_end].to_vec()),
            TIMECODE => {
                out.cluster_time = b[pos..body_end].iter().fold(0u64, |a, x| (a << 8) | *x as u64);
            }
            SIMPLE_BLOCK | BLOCK => {
                let mut p = pos;
                if vint(b, &mut p, false).is_some() && p + 3 <= body_end {
                    let rel = i16::from_be_bytes([b[p], b[p + 1]]) as i64;
                    p += 3; // timecode and flags; MediaRecorder writes no lacing
                    let t = (out.cluster_time as i64 + rel).max(0) as u64;
                    out.packets.push((t, b[p..body_end].to_vec()));
                }
            }
            _ => {}
        }
        pos = body_end;
    }
}

/// Opus samples (48 kHz) in one packet, from its TOC byte.
fn opus_samples(p: &[u8]) -> u64 {
    let Some(&toc) = p.first() else { return 0 };
    let config = toc >> 3;
    let frame = match config {
        0..=11 => [480, 960, 1920, 2880][(config % 4) as usize],
        12..=15 => [480, 960][(config % 2) as usize],
        _ => [120, 240, 480, 960][(config % 4) as usize],
    };
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => p.get(1).map(|c| (c & 0x3F) as u64).unwrap_or(1),
    };
    frame * frames
}

/// A WebM/Opus recording (what Chromium's MediaRecorder makes) as Ogg/Opus, which is
/// what Telegram and Discord expect for voice messages. Returns the duration in seconds.
pub fn webm_to_ogg(src: &Path, dst: &Path) -> Result<f64, String> {
    let data = std::fs::read(src).map_err(|e| e.to_string())?;
    let mut o = Opus { head: None, packets: Vec::new(), cluster_time: 0 };
    walk(&data, 0, data.len(), &mut o);
    if o.packets.is_empty() {
        return Err("no audio in the recording".into());
    }
    let head = o.head.filter(|h| h.starts_with(b"OpusHead")).unwrap_or_else(|| {
        let mut h = b"OpusHead".to_vec();
        h.extend([1, 1, 0x38, 0x01, 0x80, 0xBB, 0, 0, 0, 0, 0]); // v1, mono, pre-skip 312, 48 kHz
        h
    });
    let pre_skip = u16::from_le_bytes([head[10], head[11]]) as u64;
    let mut tags = b"OpusTags".to_vec();
    let vendor = b"MultiZilla";
    tags.extend((vendor.len() as u32).to_le_bytes());
    tags.extend(vendor);
    tags.extend(0u32.to_le_bytes());

    let mut out = Vec::new();
    {
        use ogg::writing::{PacketWriteEndInfo as E, PacketWriter};
        let mut w = PacketWriter::new(&mut out);
        let serial = 0x4D5A_0001;
        w.write_packet(head, serial, E::EndPage, 0).map_err(|e| e.to_string())?;
        w.write_packet(tags, serial, E::EndPage, 0).map_err(|e| e.to_string())?;
        let mut granule = 0u64;
        let n = o.packets.len();
        for (i, (_, p)) in o.packets.into_iter().enumerate() {
            granule += opus_samples(&p);
            let end = if i + 1 == n {
                E::EndStream
            } else if i % 50 == 49 {
                E::EndPage
            } else {
                E::NormalPacket
            };
            w.write_packet(p, serial, end, granule).map_err(|e| e.to_string())?;
        }
        let secs = granule.saturating_sub(pre_skip) as f64 / 48000.0;
        drop(w);
        std::fs::write(dst, &out).map_err(|e| e.to_string())?;
        Ok(secs)
    }
}

/// Telegram's waveform: 5-bit values (0–31), packed into bytes, little end first.
pub fn pack_waveform(values: &[u8]) -> Vec<u8> {
    let bits = values.len() * 5;
    let mut out = vec![0u8; bits.div_ceil(8)];
    for (i, v) in values.iter().enumerate() {
        let v = (*v).min(31) as u16;
        let bit = i * 5;
        let (byte, shift) = (bit / 8, bit % 8);
        let word = v << shift;
        out[byte] |= (word & 0xFF) as u8;
        if byte + 1 < out.len() {
            out[byte + 1] |= (word >> 8) as u8;
        }
    }
    out
}

pub fn unpack_waveform(data: &[u8]) -> Vec<u8> {
    let n = data.len() * 8 / 5;
    (0..n)
        .map(|i| {
            let bit = i * 5;
            let (byte, shift) = (bit / 8, bit % 8);
            let lo = data[byte] as u16;
            let hi = *data.get(byte + 1).unwrap_or(&0) as u16;
            (((hi << 8 | lo) >> shift) & 31) as u8
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveform_round_trip() {
        let v: Vec<u8> = (0..100).map(|i| (i * 7 % 32) as u8).collect();
        let packed = pack_waveform(&v);
        assert_eq!(packed.len(), 63);
        assert_eq!(&unpack_waveform(&packed)[..100], &v[..]);
    }

    #[test]
    fn opus_toc() {
        assert_eq!(opus_samples(&[0xF8]), 960); // CELT 20 ms, one frame
        assert_eq!(opus_samples(&[0x78]), 960); // SILK 20 ms (config 15)
        assert_eq!(opus_samples(&[0xF9]), 1920); // two frames
    }

    #[test]
    fn webm_walk() {
        // EBML header, Segment (unknown size), Tracks > TrackEntry > CodecPrivate, Cluster (unknown) > Timecode, SimpleBlock
        let mut b = vec![0x1A, 0x45, 0xDF, 0xA3, 0x80];
        b.extend([0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        let head = b"OpusHead\x01\x01\x38\x01\x80\xBB\x00\x00\x00\x00\x00";
        let mut ce = vec![0x63, 0xA2, 0x80 | head.len() as u8];
        ce.extend(head);
        let mut te = vec![0xAE, 0x80 | ce.len() as u8];
        te.extend(&ce);
        b.extend([0x16, 0x54, 0xAE, 0x6B, 0x80 | te.len() as u8]);
        b.extend(&te);
        b.extend([0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        b.extend([0xE7, 0x81, 0x00]);
        b.extend([0xA3, 0x86, 0x81, 0x00, 0x14, 0x80, 0xF8, 0x01]);
        let mut o = Opus { head: None, packets: vec![], cluster_time: 0 };
        walk(&b, 0, b.len(), &mut o);
        assert_eq!(o.head.as_deref(), Some(&head[..]));
        assert_eq!(o.packets, vec![(20, vec![0xF8, 0x01])]);
    }
}
