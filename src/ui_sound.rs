//! Quiet Apple TV-style navigation clicks, synthesized at start-up.
//! No audio assets: two short damped tones are rendered once into PCM.
//!
//! An open SDL device never goes quiet: with nothing queued, its audio thread
//! keeps writing silence to the system mixer. On Android that kept an output
//! stream running all day on the Chromecast (logcat, 02/12/2026: a block every
//! ~43 ms and the HAL output running for 35 minutes straight). There the device
//! opens on the first click and closes after `LINGER` without sounds. webOS
//! keeps the original always-open device.

use sdl2::AudioSubsystem;
use sdl2::audio::{AudioQueue, AudioSpecDesired};
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

const RATE: i32 = 48_000;
const CLOSE_WHEN_IDLE: bool = cfg!(target_os = "android");
/// How long the output stays open after the last click. Navigation keeps it
/// open, so only the first click after a pause pays for opening the device.
const LINGER: Duration = Duration::from_secs(5);

pub struct UiSound {
    // The subsystem must outlive the device; SDL reference counts it.
    audio: AudioSubsystem,
    queue: RefCell<Option<AudioQueue<i16>>>,
    last: Cell<Option<Instant>>,
    tick: Vec<i16>,
    select: Vec<i16>,
}

/// A soft "tock": a high partial for the click, a low one for body,
/// both with a 1 ms attack and fast exponential decay.
fn tone(high: f32, low: f32, decay_ms: f32, gain: f32) -> Vec<i16> {
    let length = (RATE as f32 * decay_ms * 5. / 1000.) as usize;
    (0..length)
        .map(|n| {
            let t = n as f32 / RATE as f32;
            let attack = (t / 0.001).min(1.);
            let body = (-t / (decay_ms / 1000.)).exp();
            let click = (-t / (decay_ms / 2500.)).exp();
            let wave = 0.6 * (std::f32::consts::TAU * high * t).sin() * click
                + 0.4 * (std::f32::consts::TAU * low * t).sin() * body;
            (wave * attack * gain * i16::MAX as f32) as i16
        })
        .collect()
}

fn open(audio: &AudioSubsystem) -> Option<AudioQueue<i16>> {
    let spec = AudioSpecDesired {
        freq: Some(RATE),
        channels: Some(1),
        samples: Some(512),
    };
    let queue = audio.open_queue::<i16, _>(None, &spec).ok()?;
    queue.resume();
    Some(queue)
}

impl UiSound {
    pub fn new(sdl: &sdl2::Sdl) -> Option<Self> {
        let audio = sdl.audio().ok()?;
        // Opening once still tells whether there is an output at all; on
        // Android the probe closes right away.
        let probe = open(&audio)?;
        let queue = if CLOSE_WHEN_IDLE {
            drop(probe);
            None
        } else {
            Some(probe)
        };
        Some(Self {
            audio,
            queue: RefCell::new(queue),
            last: Cell::new(None),
            tick: tone(2100., 420., 9., 0.10),
            select: tone(1500., 300., 14., 0.13),
        })
    }

    fn play(&self, samples: &[i16]) {
        let mut slot = self.queue.borrow_mut();
        if slot.is_none() {
            *slot = open(&self.audio);
        }
        if let Some(queue) = slot.as_ref() {
            // Rapid moves restart the click instead of stacking a backlog.
            queue.clear();
            let _ = queue.queue_audio(samples);
        }
        self.last.set(Some(Instant::now()));
    }

    pub fn tick(&self) {
        self.play(&self.tick);
    }

    pub fn select(&self) {
        self.play(&self.select);
    }

    /// Called once per main-loop pass (at most every 250 ms when idle):
    /// closes the device after `LINGER` without clicks.
    pub fn idle(&self) {
        if !CLOSE_WHEN_IDLE {
            return;
        }
        let Some(last) = self.last.get() else {
            return;
        };
        if last.elapsed() < LINGER {
            return;
        }
        let mut slot = self.queue.borrow_mut();
        if slot.as_ref().is_some_and(|queue| queue.size() > 0) {
            return;
        }
        *slot = None;
        self.last.set(None);
    }
}
