//! The sound of the room: what the microphone hears besides the speaker.
//!
//! Both parts come from the phone version (MagiTranslator: `HighPass`,
//! `NoiseGate`). `HighPass` takes out the rumble below the voice (air
//! conditioning, a car, footsteps). `NoiseGate` follows how loud the room is
//! and says how loud a frame must be to be the voice of somebody near.

use std::collections::VecDeque;

/// Low male voices start at about 85 Hz.
const CUTOFF_HZ: f64 = 80.0;

/// Second-order Butterworth high-pass filter for 16 kHz audio.
pub struct HighPass {
    b0: f64,
    b1: f64,
    a1: f64,
    a2: f64,
    x: [f64; 2],
    y: [f64; 2],
}

impl HighPass {
    pub fn new(sample_rate: usize) -> HighPass {
        let w = 2.0 * std::f64::consts::PI * CUTOFF_HZ / sample_rate as f64;
        let cos = w.cos();
        let alpha = w.sin() / std::f64::consts::SQRT_2; // Q = 1/sqrt(2)
        let a0 = 1.0 + alpha;
        HighPass {
            b0: (1.0 + cos) / 2.0 / a0,
            b1: -(1.0 + cos) / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    pub fn process(&mut self, sample: f32) -> f32 {
        let x = sample as f64;
        let y = self.b0 * (x + self.x[1]) + self.b1 * self.x[0]
            - self.a1 * self.y[0]
            - self.a2 * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y as f32
    }
}

/// Levels kept: 6 s of 100 ms frames.
const WINDOW: usize = 60;
/// A voice is this many times louder than the room (6 dB).
const VOICE_RATIO: f32 = 2.0;
/// A sound that does not stop is let go below this many times its quiet end.
const LASTING_RATIO: f32 = 1.6;
/// Never lower than this (-54 dBFS): a faint sound in a silent room is not a voice. At 0.006 (-44 dBFS) half of
/// the words of a soft voice at -44 dBFS were lost before recognition.
const MIN_GATE: f32 = 0.002;
/// The soft end of somebody's speech is still this many times louder than the room (2 dB).
const SOFT_RATIO: f32 = 1.26;
/// A room louder than this is not trusted.
const ROOM_MAX: f32 = 0.0915;
/// Taken as the level of the room before anything has been heard.
const ROOM_AT_START: f32 = 0.0037;
/// Frames needed before the quiet end of all frames counts (3 s).
const ALL_FRAMES: usize = 30;
/// Frames of the room needed before their median counts (1 s).
const QUIET_FRAMES: usize = 10;
/// A steady loud sound (water, a fan) hardly changes from frame to frame: a
/// voice then only has to rise a little above its louder frames.
const STEADY_ROOM: f32 = 0.0092;
const STEADY_RATIO: f32 = 1.3;
const STEADY_MARGIN: f32 = 1.2;

/// Tells a near voice from the room by the level (RMS, full scale 1) of 100 ms frames.
///
/// The room is the median of the frames that were no voice. A sound that
/// begins loud and does not stop would never be among them, so the 10th
/// percentile of all frames counts too, with a smaller ratio: in a long talk
/// without pauses it is the soft end of the speech itself. (The phone takes
/// both with the full ratio. Here that cut long talks short: public read
/// speech, 5% of letters wrong became 13%.)
#[derive(Default)]
pub struct NoiseGate {
    all: VecDeque<f32>,
    quiet: VecDeque<f32>,
}

impl NoiseGate {
    /// Whether a frame of this level is a near voice.
    pub fn is_voice(&mut self, rms: f32) -> bool {
        let voice = rms > self.threshold();
        push(&mut self.all, rms);
        voice
    }

    /// A frame that was no voice, near or far: the sound of the room itself.
    pub fn hear_room(&mut self, rms: f32) {
        push(&mut self.quiet, rms);
    }

    /// The level a voice has to pass now, and the level taken as the room (for the log).
    pub fn levels(&self) -> (f32, f32) {
        let room = if self.quiet.len() >= QUIET_FRAMES {
            percentile(&self.quiet, 50).min(ROOM_MAX)
        } else {
            ROOM_AT_START
        };
        (self.threshold(), room)
    }

    /// Whether a frame below the gate is still louder than the room and than any sound that does not stop
    /// (a hum has a pitch too).
    pub fn above_room(&self, rms: f32) -> bool {
        let mut room = self.levels().1;
        // a sound with a pitch is never among the quiet frames
        if self.quiet.len() < QUIET_FRAMES && self.all.len() >= ALL_FRAMES {
            room = room.max(percentile(&self.all, 10));
        }
        rms > room * SOFT_RATIO
    }

    fn threshold(&self) -> f32 {
        let mut gate = ROOM_AT_START * VOICE_RATIO;
        if self.quiet.len() >= QUIET_FRAMES {
            let room = percentile(&self.quiet, 50).min(ROOM_MAX);
            gate = room * VOICE_RATIO;
            if room >= STEADY_ROOM {
                let steady = percentile(&self.quiet, 90) * STEADY_MARGIN;
                gate = gate.min(steady.max(room * STEADY_RATIO));
            }
        }
        if self.all.len() >= ALL_FRAMES {
            gate = gate.max(percentile(&self.all, 10).min(ROOM_MAX) * LASTING_RATIO);
        }
        gate.max(MIN_GATE)
    }
}

fn push(window: &mut VecDeque<f32>, level: f32) {
    if window.len() == WINDOW {
        window.pop_front();
    }
    window.push_back(level);
}

/// `levels` is not empty.
fn percentile(levels: &VecDeque<f32>, percent: usize) -> f32 {
    let mut sorted: Vec<f32> = levels.iter().copied().collect();
    sorted.sort_by(f32::total_cmp);
    sorted[(sorted.len() * percent / 100).min(sorted.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(g: &mut NoiseGate, rms: f32) -> bool {
        let voice = g.is_voice(rms);
        if !voice {
            g.hear_room(rms);
        }
        voice
    }

    fn level_after(hz: f32) -> f32 {
        let mut f = HighPass::new(16000);
        let out: Vec<f32> = (0..32000)
            .map(|i| (i as f32 * hz * 2.0 * std::f32::consts::PI / 16000.0).sin())
            .map(|x| f.process(x))
            .collect();
        let tail = &out[16000..];
        (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt() * 2f32.sqrt()
    }

    #[test]
    fn rumble_goes_and_voice_stays() {
        assert!(level_after(20.0) < 0.08);
        assert!(level_after(40.0) < 0.3);
        assert!((level_after(80.0) - 0.707).abs() < 0.02);
        assert!(level_after(200.0) > 0.97);
        assert!(level_after(3000.0) > 0.99);
    }

    #[test]
    fn quiet_room() {
        let mut g = NoiseGate::default();
        assert!(heard(&mut g, 0.02)); // the first word, at once
        for _ in 0..20 {
            assert!(!heard(&mut g, 0.001));
        }
        assert!(!heard(&mut g, 0.0019));
        assert!(heard(&mut g, 0.004));
    }

    #[test]
    fn a_soft_voice_in_a_silent_room() {
        let mut g = NoiseGate::default();
        for _ in 0..20 {
            assert!(!heard(&mut g, 0.0003));
        }
        assert!(!heard(&mut g, 0.0015));
        assert!(heard(&mut g, 0.0032)); // -50 dBFS
    }

    #[test]
    fn a_sound_that_does_not_stop_becomes_the_room() {
        let mut g = NoiseGate::default();
        for _ in 0..20 {
            heard(&mut g, 0.001);
        }
        let voices = (0..100).filter(|_| heard(&mut g, 0.03)).count();
        assert!(voices < 60, "{voices}");
        assert!(!heard(&mut g, 0.03));
        assert!(heard(&mut g, 0.06));
    }

    #[test]
    fn a_long_talk_does_not_become_the_room() {
        let mut g = NoiseGate::default();
        for _ in 0..20 {
            heard(&mut g, 0.002);
        }
        // syllables, and a short gap every half second
        for i in 0..600 {
            let gap = i % 5 == 4;
            assert_eq!(heard(&mut g, if gap { 0.002 } else { 0.05 }), !gap);
        }
    }
}
