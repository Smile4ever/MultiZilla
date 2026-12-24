//! A call's sound: the microphone and the speakers (cpal), Opus (libopus, as Rust), and
//! WebRTC's echo canceller AEC3 with noise suppression and gain control (aec3), so the other
//! side doesn't hear itself back from your speakers.
//!
//! Everything runs at 48 kHz mono in 10 ms frames, as Opus and AEC3 want it. The devices'
//! own rate and channels are converted in their callbacks. cpal's streams live on a thread
//! of their own (they can't move between threads), until the call ends.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

pub const RATE: usize = 48_000;
/// 10 ms
pub const FRAME: usize = RATE / 100;
/// what goes into one Opus packet: 20 ms
pub const PACKET: usize = 2 * FRAME;

/// Linear resampling between two rates, one channel. Good enough for speech.
pub struct Resampler {
    step: f64,
    pos: f64,
    last: f32,
}

impl Resampler {
    pub fn new(from: usize, to: usize) -> Resampler {
        Resampler { step: from as f64 / to as f64, pos: 0.0, last: 0.0 }
    }

    /// Converts `input` and appends the result to `out`.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.step - 1.0).abs() < 1e-9 {
            out.extend_from_slice(input);
            return;
        }
        // pos counts input samples; index -1 is the last sample of the piece before
        let last = self.last;
        let at = |k: isize| if k < 0 { last } else { input[k as usize] };
        while (self.pos.floor() as isize) + 1 < input.len() as isize {
            let i = self.pos.floor() as isize;
            let frac = (self.pos - i as f64) as f32;
            let (a, b) = (at(i), at(i + 1));
            out.push(a + (b - a) * frac);
            self.pos += self.step;
        }
        self.pos -= input.len() as f64;
        if let Some(l) = input.last() {
            self.last = *l;
        }
    }
}

/// What the speakers play: the other side's voice at 48 kHz, waiting for the device.
#[derive(Default)]
pub struct PlayBuf {
    samples: VecDeque<f32>,
    /// started: enough is buffered to play without gaps (again after running dry)
    playing: bool,
}

/// buffered before playing starts: 60 ms
const PREBUFFER: usize = 6 * FRAME;
/// more than this waiting (the network caught up) and the oldest goes: 300 ms
const MAX_BUFFERED: usize = 30 * FRAME;

impl PlayBuf {
    pub fn push(&mut self, s: &[f32]) {
        self.samples.extend(s.iter().copied());
        if self.samples.len() > MAX_BUFFERED {
            let extra = self.samples.len() - PREBUFFER;
            self.samples.drain(..extra);
        }
    }

    #[cfg(test)]
    pub fn buffered(&self) -> usize {
        self.samples.len()
    }

    fn pop(&mut self) -> f32 {
        if !self.playing {
            if self.samples.len() < PREBUFFER {
                return 0.0;
            }
            self.playing = true;
        }
        match self.samples.pop_front() {
            Some(s) => s,
            None => {
                self.playing = false;
                0.0
            }
        }
    }
}

/// The microphone and the speakers, open while the call lasts.
pub struct Devices {
    stop: std::sync::mpsc::Sender<()>,
}

impl Drop for Devices {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

fn input<T>(device: &cpal::Device, config: &cpal::StreamConfig, tx: Sender<Vec<f32>>) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels.max(1) as usize;
    let mut rs = Resampler::new(config.sample_rate as usize, RATE);
    let mut mono = Vec::new();
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                mono.clear();
                // the first channel: a microphone's others are copies, or another microphone
                mono.extend(data.chunks(channels).map(|c| c[0].to_sample::<f32>()));
                let mut out = Vec::with_capacity(mono.len() * 2);
                rs.push(&mono, &mut out);
                let _ = tx.send(out);
            },
            |e| log::warn!("call: microphone: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

fn output<T>(device: &cpal::Device, config: &cpal::StreamConfig, play: Arc<Mutex<PlayBuf>>) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels.max(1) as usize;
    let mut rs = Resampler::new(RATE, config.sample_rate as usize);
    let mut from = Vec::new();
    let mut to: VecDeque<f32> = VecDeque::new();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let frames = data.len() / channels;
                // enough 48 kHz samples resampled for this callback
                while to.len() < frames {
                    from.clear();
                    {
                        let mut p = play.lock().unwrap();
                        from.extend((0..FRAME / 2).map(|_| p.pop()));
                    }
                    let mut out = Vec::new();
                    rs.push(&from, &mut out);
                    to.extend(out);
                }
                for frame in data.chunks_mut(channels) {
                    let s = to.pop_front().unwrap_or(0.0);
                    for x in frame {
                        *x = T::from_sample(s);
                    }
                }
            },
            |e| log::warn!("call: speakers: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

macro_rules! by_format {
    ($fmt:expr, $f:ident, $($a:expr),*) => {
        match $fmt {
            cpal::SampleFormat::F32 => $f::<f32>($($a),*),
            cpal::SampleFormat::I16 => $f::<i16>($($a),*),
            cpal::SampleFormat::I32 => $f::<i32>($($a),*),
            cpal::SampleFormat::U16 => $f::<u16>($($a),*),
            cpal::SampleFormat::F64 => $f::<f64>($($a),*),
            other => Err(format!("sample format {other} not supported")),
        }
    };
}

impl Devices {
    /// Opens the default microphone and speakers. The microphone's sound comes on `capture`
    /// (48 kHz mono, in pieces as the device gives them); the speakers play `play`.
    pub fn open(capture: Sender<Vec<f32>>, play: Arc<Mutex<PlayBuf>>) -> Result<Devices, String> {
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        std::thread::Builder::new()
            .name("call-audio".into())
            .spawn(move || {
                let open = || -> Result<(Option<cpal::Stream>, Option<cpal::Stream>), String> {
                    let host = cpal::default_host();
                    // no microphone: the call still goes (you hear them, they hear nothing)
                    let mic = match host.default_input_device() {
                        Some(d) => {
                            let c = d.default_input_config().map_err(|e| e.to_string())?;
                            let s = by_format!(c.sample_format(), input, &d, &c.config(), capture.clone())?;
                            s.play().map_err(|e| e.to_string())?;
                            Some(s)
                        }
                        None => {
                            log::warn!("call: no microphone");
                            None
                        }
                    };
                    let spk = match host.default_output_device() {
                        Some(d) => {
                            let c = d.default_output_config().map_err(|e| e.to_string())?;
                            let s = by_format!(c.sample_format(), output, &d, &c.config(), play.clone())?;
                            s.play().map_err(|e| e.to_string())?;
                            Some(s)
                        }
                        None => {
                            log::warn!("call: no speakers");
                            None
                        }
                    };
                    Ok((mic, spk))
                };
                match open() {
                    Ok(streams) => {
                        let _ = ready_tx.send(Ok(()));
                        let _ = stopped.recv();
                        drop(streams);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Devices { stop })
    }
}

// ------------------------------------------------------------ the microphone's path

/// The microphone's sound to Opus packets, on a thread of its own (AEC3 keeps state that
/// stays on one thread): `capture` from the microphone, `render` what the speakers play (for
/// the echo canceller), `packets` the result, 20 ms each. Ends when the microphone's sender goes.
pub fn microphone_path(capture: Receiver<Vec<f32>>, render: Receiver<Vec<f32>>, muted: Arc<AtomicBool>, packets: mpsc::UnboundedSender<Vec<u8>>) -> Result<(), String> {
    let mut enc = Encoder::new()?;
    std::thread::Builder::new()
        .name("call-microphone".into())
        .spawn(move || {
            let mut echo = Echo::new();
            let mut pending: Vec<f32> = Vec::new();
            let mut packet: Vec<f32> = Vec::with_capacity(PACKET);
            loop {
                let got = capture.recv_timeout(Duration::from_millis(100));
                for r in render.try_iter() {
                    echo.render(&r);
                }
                match got {
                    Ok(s) => pending.extend(s),
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                while pending.len() >= FRAME {
                    let mut frame: Vec<f32> = pending.drain(..FRAME).collect();
                    echo.capture(&mut frame);
                    packet.extend(frame);
                    if packet.len() < PACKET {
                        continue;
                    }
                    if muted.load(Ordering::Relaxed) {
                        packet.iter_mut().for_each(|x| *x = 0.0);
                    }
                    if let Some(p) = enc.encode(&packet) {
                        if packets.send(p).is_err() {
                            return;
                        }
                    }
                    packet.clear();
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ------------------------------------------------------------ Opus

pub struct Encoder(*mut unsafe_libopus::OpusEncoder);
// libopus' state is plain memory, used by one task at a time
unsafe impl Send for Encoder {}

impl Encoder {
    pub fn new() -> Result<Encoder, String> {
        let mut err = 0;
        let e = unsafe { unsafe_libopus::opus_encoder_create(RATE as i32, 1, unsafe_libopus::OPUS_APPLICATION_VOIP, &mut err) };
        if e.is_null() || err != unsafe_libopus::OPUS_OK {
            return Err(format!("Opus encoder: error {err}"));
        }
        unsafe {
            // as tgcalls: up to 32 kbit/s, with forward error correction
            unsafe_libopus::opus_encoder_ctl!(e, unsafe_libopus::OPUS_SET_BITRATE_REQUEST, 32000);
            unsafe_libopus::opus_encoder_ctl!(e, unsafe_libopus::OPUS_SET_INBAND_FEC_REQUEST, 1);
            unsafe_libopus::opus_encoder_ctl!(e, unsafe_libopus::OPUS_SET_PACKET_LOSS_PERC_REQUEST, 10);
        }
        Ok(Encoder(e))
    }

    /// One packet of 20 ms.
    pub fn encode(&mut self, pcm: &[f32]) -> Option<Vec<u8>> {
        let mut out = vec![0u8; 1500];
        let n = unsafe { unsafe_libopus::opus_encode_float(self.0, pcm.as_ptr(), pcm.len() as i32, out.as_mut_ptr(), out.len() as i32) };
        if n < 0 {
            return None;
        }
        out.truncate(n as usize);
        Some(out)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { unsafe_libopus::opus_encoder_destroy(self.0) }
    }
}

pub struct Decoder(*mut unsafe_libopus::OpusDecoder);
unsafe impl Send for Decoder {}

impl Decoder {
    pub fn new() -> Result<Decoder, String> {
        let mut err = 0;
        let d = unsafe { unsafe_libopus::opus_decoder_create(RATE as i32, 1, &mut err) };
        if d.is_null() || err != unsafe_libopus::OPUS_OK {
            return Err(format!("Opus decoder: error {err}"));
        }
        Ok(Decoder(d))
    }

    /// The samples of a packet; `None` for a lost one (Opus fills the gap).
    pub fn decode(&mut self, packet: Option<&[u8]>) -> Vec<f32> {
        // up to 120 ms
        let mut out = vec![0f32; 6 * PACKET * 2];
        let (p, len) = packet.map(|p| (p.as_ptr(), p.len() as i32)).unwrap_or((std::ptr::null(), 0));
        let frame = if packet.is_some() { out.len() as i32 } else { PACKET as i32 };
        let n = unsafe { unsafe_libopus::opus_decode_float(self.0, p, len, out.as_mut_ptr(), frame, 0) };
        if n < 0 {
            return Vec::new();
        }
        out.truncate(n as usize);
        out
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { unsafe_libopus::opus_decoder_destroy(self.0) }
    }
}

// ------------------------------------------------------------ echo

/// AEC3 with noise suppression and gain control, in 10 ms frames: the far end ("render",
/// what the speakers play) and the microphone ("capture").
pub struct Echo {
    pipeline: Option<aec3::pipelines::linear::LinearPipeline>,
    render: Vec<f32>,
}

impl Echo {
    pub fn new() -> Echo {
        let format = aec3::nodes::audio::AudioFormat::ten_ms(RATE as u32, 1);
        let pipeline = aec3::pipelines::linear::builder(format, format)
            .initial_delay_ms(100)
            .build()
            .map_err(|e| log::warn!("call: no echo cancelling: {e}"))
            .ok();
        Echo { pipeline, render: Vec::new() }
    }

    /// What the speakers will play.
    pub fn render(&mut self, s: &[f32]) {
        let Some(p) = &mut self.pipeline else { return };
        self.render.extend_from_slice(s);
        while self.render.len() >= FRAME {
            let frame: Vec<f32> = self.render.drain(..FRAME).collect();
            if let Err(e) = p.handle_render_frame(&frame) {
                log::debug!("call: echo render: {e}");
            }
        }
    }

    /// One 10 ms frame of the microphone, cleaned in place.
    pub fn capture(&mut self, frame: &mut [f32]) {
        let Some(p) = &mut self.pipeline else { return };
        let mut out = vec![0f32; frame.len()];
        match p.process_capture_frame(frame, &mut out) {
            Ok(true) => frame.copy_from_slice(&out),
            Ok(false) => {}
            Err(e) => log::debug!("call: echo capture: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_lengths() {
        let mut r = Resampler::new(44_100, 48_000);
        let mut out = Vec::new();
        for _ in 0..100 {
            r.push(&[0.5f32; 441], &mut out);
        }
        // 1 s in, about 1 s out
        assert!((out.len() as i64 - 48_000).abs() < 3, "{}", out.len());
        // a constant stays constant (after the first sample, which starts from silence)
        assert!(out[1..].iter().all(|s| (*s - 0.5).abs() < 1e-6));
        let mut same = Resampler::new(48_000, 48_000);
        let mut o = Vec::new();
        same.push(&[1.0, 2.0], &mut o);
        assert_eq!(o, vec![1.0, 2.0]);
    }

    #[test]
    fn opus_round_trip() {
        let mut e = Encoder::new().unwrap();
        let mut d = Decoder::new().unwrap();
        let tone: Vec<f32> = (0..PACKET).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        for _ in 0..5 {
            let p = e.encode(&tone).unwrap();
            assert!(!p.is_empty());
            assert_eq!(d.decode(Some(&p)).len(), PACKET);
        }
        assert_eq!(d.decode(None).len(), PACKET);
    }

    #[test]
    fn play_buffer_waits_then_plays() {
        let mut b = PlayBuf::default();
        b.push(&[1.0; FRAME]);
        assert_eq!(b.pop(), 0.0); // not enough yet
        b.push(&[1.0; PREBUFFER]);
        assert_eq!(b.pop(), 1.0);
    }

    #[test]
    fn echo_frames() {
        let mut e = Echo::new();
        e.render(&[0.0; FRAME * 3]);
        let mut f = [0.1f32; FRAME];
        e.capture(&mut f);
    }
}
