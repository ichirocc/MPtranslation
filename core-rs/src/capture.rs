//! Microphone capture: the device callback (real-time thread) writes into a
//! lock-free ring; one capture thread resamples to 16 kHz mono and runs the VAD.
//!
//! Threads:
//!   audio callback --(SPSC ring)--> capture thread --(callbacks)--> runtime
//! The capture thread owns the audio stream, so the stream never moves between
//! threads. `stop` joins the thread; the utterance in progress is flushed.

use crate::ring::{self, Consumer, Producer};
use crate::vad::{Resampler, Vad, VadSink, SAMPLE_RATE};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// About 16 s at 48 kHz.
const RING_CAPACITY: usize = 1 << 20;
/// Longest wait for the audio driver to open the microphone.
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);

/// Takes the utterance so far (`VadSink::so_far`).
pub type SoFar = Box<dyn FnMut(&[f32]) + Send>;

pub struct Callbacks {
    pub alloc_id: Box<dyn FnMut() -> i64 + Send>,
    pub on_end: Box<dyn FnMut(i64, usize) + Send>,
    pub on_chunk: Box<dyn FnMut(i64, Vec<f32>) + Send>,
    pub on_partial: Box<dyn FnMut(i64, Vec<f32>) + Send>,
    pub on_pause: Box<dyn FnMut(i64, u64, Vec<f32>) + Send>,
    pub on_so_far: SoFar,
    /// one log line per utterance: how loud it was against the room (no text)
    pub on_levels: Box<dyn FnMut(i64, String) + Send>,
    pub on_error: Box<dyn FnMut(&str) + Send>,
}

struct Sink<'a>(&'a mut Callbacks);

impl VadSink for Sink<'_> {
    fn alloc_id(&mut self) -> i64 {
        (self.0.alloc_id)()
    }
    fn ended(&mut self, id: i64, ago_ms: usize) {
        (self.0.on_end)(id, ago_ms)
    }
    fn chunk(&mut self, id: i64, pcm: Vec<f32>) {
        (self.0.on_chunk)(id, pcm)
    }
    fn partial(&mut self, id: i64, pcm: Vec<f32>) {
        (self.0.on_partial)(id, pcm)
    }
    fn pause(&mut self, id: i64, pause: u64, pcm: Vec<f32>) {
        (self.0.on_pause)(id, pause, pcm)
    }
    fn so_far(&mut self, pcm: &[f32]) {
        (self.0.on_so_far)(pcm)
    }
    fn levels(&mut self, id: i64, line: String) {
        (self.0.on_levels)(id, line)
    }
}

#[derive(Default)]
pub struct Capture {
    stop: Option<Arc<AtomicBool>>,
    thread: Option<JoinHandle<()>>,
    /// how many channels the microphone gives (mixed into one), and at what rate; 0 before it is open
    pub channels: usize,
    pub rate: u32,
}

impl Capture {
    /// Opens the default microphone and starts segmenting. False when no device could be opened.
    pub fn start(&mut self, vad: Vad, mut cbs: Callbacks) -> bool {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Option<(usize, u32)>>(1);
        let stop_t = stop.clone();
        let handle = std::thread::Builder::new()
            .name("magi-capture".into())
            .spawn(move || {
                let (producer, consumer) = ring::ring(RING_CAPACITY);
                let lost = Arc::new(AtomicBool::new(false));
                let opened = device::open(producer, lost.clone());
                let Ok((stream, rate, ch)) = opened else {
                    let _ = ready_tx.send(None);
                    return;
                };
                crate::runtime::mark_worker(crate::runtime::Worker::Capture);
                let _ = ready_tx.send(Some((ch, rate)));
                // `stream` stays alive (and keeps capturing) until this closure returns.
                let _stream = stream;
                run(consumer, rate, &stop_t, &lost, vad, &mut cbs);
            });
        let Ok(handle) = handle else { return false };
        match ready_rx.recv_timeout(OPEN_TIMEOUT) {
            Ok(Some((ch, rate))) => {
                self.stop = Some(stop);
                self.thread = Some(handle);
                (self.channels, self.rate) = (ch, rate);
                true
            }
            Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                let _ = handle.join();
                false
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // The audio driver does not answer. Not joined (it might never
                // return); if the device opens later the thread sees the stop
                // flag and ends by itself.
                stop.store(true, Ordering::SeqCst);
                false
            }
        }
    }

    /// A recording (16 kHz) instead of the microphone, as fast as it was spoken; for measurements.
    /// The room is silent after it, until `stop`.
    pub fn play(&mut self, sound: Vec<f32>, mut vad: Vad, mut cbs: Callbacks) -> bool {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = stop.clone();
        let step = SAMPLE_RATE / 10;
        let handle = std::thread::Builder::new()
            .name("magi-capture".into())
            .spawn(move || {
                crate::runtime::mark_worker(crate::runtime::Worker::Capture);
                let begun = Instant::now();
                for n in 1.. {
                    // by the clock: a slow step does not make the next ones late
                    let due = begun + Duration::from_millis(100) * n;
                    std::thread::sleep(due.saturating_duration_since(Instant::now()));
                    if stop_t.load(Ordering::SeqCst) {
                        return vad.flush(&mut Sink(&mut cbs));
                    }
                    let from = (step * (n as usize - 1)).min(sound.len());
                    let mut now = sound[from..(from + step).min(sound.len())].to_vec();
                    now.resize(step, 0.0);
                    vad.feed(&now, &mut Sink(&mut cbs));
                }
            });
        self.thread = handle.ok();
        self.stop = Some(stop);
        self.thread.is_some()
    }

    pub fn stop(&mut self) {
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::SeqCst);
        }
        if let Some(t) = self.thread.take() {
            // Called from a host callback on the capture thread itself: it sees
            // the stop flag and ends on its own; joining would wait forever.
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    mut cons: Consumer,
    rate: u32,
    stop: &AtomicBool,
    lost: &AtomicBool,
    mut vad: Vad,
    cbs: &mut Callbacks,
) {
    let mut rs = Resampler::new(rate);
    let mut raw = Vec::new();
    let mut pcm = Vec::new();
    loop {
        for _ in 0..5 {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        raw.clear();
        pcm.clear();
        cons.pop_into(&mut raw);
        rs.process(&raw, &mut pcm);
        if stop.load(Ordering::SeqCst) || lost.load(Ordering::SeqCst) {
            // Stop or disconnect: the utterance in progress is translated, not dropped (No.21).
            vad.append_pending(&pcm);
            vad.flush(&mut Sink(cbs));
            if !stop.load(Ordering::SeqCst) {
                (cbs.on_error)("mic_disconnected");
            }
            return;
        }
        vad.feed(&pcm, &mut Sink(cbs));
    }
}

#[cfg(windows)]
mod device {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{ErrorKind, Sample, SampleFormat, SizedSample};

    pub fn open(
        producer: Producer,
        lost: Arc<AtomicBool>,
    ) -> Result<(cpal::Stream, u32, usize), ()> {
        let host = cpal::default_host();
        let dev = host.default_input_device().ok_or(())?;
        let sup = dev.default_input_config().map_err(|_| ())?;
        let cfg = sup.config();
        let rate = cfg.sample_rate;
        let ch = cfg.channels as usize;
        let stream = match sup.sample_format() {
            SampleFormat::F32 => build::<f32>(&dev, cfg, ch, producer, lost),
            SampleFormat::I16 => build::<i16>(&dev, cfg, ch, producer, lost),
            SampleFormat::I32 => build::<i32>(&dev, cfg, ch, producer, lost),
            SampleFormat::U16 => build::<u16>(&dev, cfg, ch, producer, lost),
            SampleFormat::U8 => build::<u8>(&dev, cfg, ch, producer, lost),
            SampleFormat::I8 => build::<i8>(&dev, cfg, ch, producer, lost),
            _ => Err(()),
        }?;
        stream.play().map_err(|_| ())?;
        Ok((stream, rate, ch))
    }

    fn build<T>(
        dev: &cpal::Device,
        cfg: cpal::StreamConfig,
        ch: usize,
        mut producer: Producer,
        lost: Arc<AtomicBool>,
    ) -> Result<cpal::Stream, ()>
    where
        T: SizedSample + Sample + Send + 'static,
        f32: cpal::FromSample<T>,
    {
        let ch = ch.max(1);
        let mut mono: Vec<f32> = Vec::with_capacity(4096);
        let on_data = move |data: &[T], _: &cpal::InputCallbackInfo| {
            // Down-mix to mono; the buffer only grows the first few calls.
            mono.clear();
            for frame in data.chunks(ch) {
                let s: f32 = frame.iter().map(|&v| v.to_sample::<f32>()).sum();
                mono.push(s / frame.len() as f32);
            }
            producer.push(&mono);
        };
        let on_err = move |e: cpal::Error| {
            // A rerouted default device keeps running; anything that ends the stream is a loss.
            if !matches!(e.kind(), ErrorKind::DeviceChanged | ErrorKind::Xrun) {
                lost.store(true, Ordering::SeqCst);
            }
        };
        dev.build_input_stream::<T, _, _>(cfg, on_data, on_err, None)
            .map_err(|_| ())
    }
}

#[cfg(not(windows))]
mod device {
    use super::*;
    /// Microphone capture is only built for Windows.
    pub struct NoStream;
    pub fn open(_producer: Producer, _lost: Arc<AtomicBool>) -> Result<(NoStream, u32, usize), ()> {
        Err(())
    }
}
