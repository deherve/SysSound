//! Audio engine: captures what apps play into a virtual output device (loopback),
//! runs EQ / effects / gain, and plays the result on the real output device.
use crate::i18n::tr;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use std::collections::VecDeque;
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// frames waiting between capture and output (latency probe / diagnostics)
/// output frames that had no captured audio waiting (underruns = crackles)
pub static UNDERRUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub static DEPTH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// set by the UI only while a spectrum is on screen: otherwise the output callback skips the tap work
pub static SPEC_ON: AtomicBool = AtomicBool::new(false);

pub const BANDS: usize = 10;
const FREQS: [f32; BANDS] = [62.5, 121.5, 225.0, 416.5, 770.5, 1425.0, 2645.0, 4895.0, 9060.0, 13885.0];

/// Effect levels are 0..10 (0 = off). `q` is the per-band bandwidth knob.
#[derive(Clone, PartialEq)]
pub struct Params {
    pub gains: [f32; BANDS],
    pub q: [f32; BANDS],
    pub bass: f32,
    pub clarity: f32,
    pub surround: f32,
    pub comp: f32,
    pub ambience: f32,
    pub limiter: bool,
    pub mute: bool,
    /// -1 (left only) .. +1 (right only)
    pub balance: f32,
    pub mono: bool,
    pub gain: f32,
}

pub const Q_DEFAULT: f32 = 1.4;

impl Default for Params {
    fn default() -> Self {
        Params { gains: [0.0; BANDS], q: [Q_DEFAULT; BANDS], bass: 0.0, clarity: 0.0, surround: 0.0, comp: 0.0, ambience: 0.0, limiter: false, mute: false, balance: 0.0, mono: false, gain: 0.0 }
    }
}

#[derive(Clone)]
pub struct Engine {
    pub params: Arc<Mutex<Params>>,
    /// (virtual input device name, real output device name); None = engine stopped
    pub target: Arc<Mutex<Option<(String, String)>>>,
    pub status: Arc<Mutex<String>>,
    /// the streams cannot be kept running: the UI gives the sound back to the real output until they are stable again
    pub failed: Arc<AtomicBool>,
    /// last output samples (mono) + sample rate, for the spectrum analyser
    pub tap: Arc<Mutex<(f32, VecDeque<f32>)>>,
}

impl Engine {
    pub fn start() -> Self {
        let e = Engine { params: Default::default(), target: Default::default(), status: Arc::new(Mutex::new(tr("Moteur arrêté", "Engine stopped").into())), failed: Default::default(), tap: Default::default() };
        let e2 = e.clone();
        std::thread::spawn(move || e2.supervise());
        e
    }

    // Rebuilds the streams when the target changes or a stream fails (device unplugged, etc.).
    fn supervise(self) {
        let err = Arc::new(AtomicBool::new(false));
        let mut cur: Option<(String, String)> = None;
        let mut streams: Option<(Stream, Stream)> = None;
        let (mut fails, mut since) = (0u32, std::time::Instant::now());
        loop {
            std::thread::sleep(std::time::Duration::from_millis(800));
            let want = self.target.lock().unwrap().clone();
            let broke = err.swap(false, Ordering::Relaxed);
            if want == cur && !broke && (streams.is_some() || want.is_none()) {
                if fails > 0 && since.elapsed().as_secs() >= 5 {
                    fails = 0; // stable again (a stream that opens then dies at once must not make the output flip back and forth)
                    self.failed.store(false, Ordering::Relaxed);
                }
                continue;
            }
            if want != cur {
                fails = 0;
                self.failed.store(false, Ordering::Relaxed);
            } else if broke {
                fails += 1;
            }
            streams = None;
            since = std::time::Instant::now();
            cur = want.clone();
            let msg = match want {
                None => tr("Moteur arrêté", "Engine stopped").to_string(),
                Some((i, o)) => match build(&i, &o, self.params.clone(), err.clone(), self.tap.clone()) {
                    Ok(s) => {
                        streams = Some(s);
                        tr("Moteur actif", "Engine running").into()
                    }
                    Err(e) => {
                        fails += 1;
                        e
                    }
                },
            };
            if fails >= 5 {
                self.failed.store(true, Ordering::Relaxed); // ~4 s without sound; keep trying in the background
            }
            *self.status.lock().unwrap() = msg;
        }
    }
}

fn find(name: &str) -> Option<cpal::Device> {
    cpal::default_host().output_devices().ok()?.find(|d| d.name().map(|n| n == name).unwrap_or(false))
}

fn build(inp: &str, out: &str, params: Arc<Mutex<Params>>, err: Arc<AtomicBool>, tap: Arc<Mutex<(f32, VecDeque<f32>)>>) -> Result<(Stream, Stream), String> {
    let din = find(inp).ok_or(tr("Périphérique virtuel introuvable", "Virtual device not found"))?;
    let dout = find(out).ok_or(tr("Sortie réelle introuvable", "Real output not found"))?;
    let cin = din.default_output_config().map_err(|e| e.to_string())?;
    let cout = dout.default_output_config().map_err(|e| e.to_string())?;
    if cin.sample_format() != SampleFormat::F32 || cout.sample_format() != SampleFormat::F32 {
        return Err(tr("Format audio non géré (float32 requis)", "Unsupported audio format (float32 required)").into());
    }
    // Different sample rates are bridged by a linear-interpolation resampler in the output callback.
    let sr = cout.sample_rate().0 as f32;
    let ratio = cin.sample_rate().0 as f32 / sr;
    tap.lock().unwrap().0 = sr;
    let (ci, co) = (cin.channels() as usize, cout.channels() as usize);
    let cap = (cin.sample_rate().0 as usize) / 5; // ~0.1 s of stereo samples: bounds the lag after a stall
    let buf: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::with_capacity(cap)));

    let b = buf.clone();
    let e = err.clone();
    let sin = din
        .build_input_stream(
            &cin.config(),
            move |d: &[f32], _| {
                let mut q = b.lock().unwrap();
                for f in d.chunks(ci) {
                    q.push_back(f[0]);
                    q.push_back(*f.get(1).unwrap_or(&f[0]));
                }
                // keep latency bounded: drop the oldest audio when the consumer lags
                while q.len() > cap {
                    q.pop_front();
                }
            },
            move |_| e.store(true, Ordering::Relaxed),
            None,
        )
        .map_err(|e| e.to_string())?;

    let mut dsp = Dsp::new(sr);
    let (mut cur, mut nxt, mut frac) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32), 1.0f32);
    let e = err;
    let mut mono: Vec<f32> = Vec::with_capacity(8192); // reused: no allocation in the audio callback
    let sout = dout
        .build_output_stream(
            &cout.config(),
            move |d: &mut [f32], _| {
                let p = params.lock().unwrap().clone();
                dsp.update(&p);
                let mut q = buf.lock().unwrap();
                mono.clear();
                let spec = SPEC_ON.load(Ordering::Relaxed);
                for f in d.chunks_mut(co) {
                    while frac >= 1.0 {
                        cur = nxt;
                        nxt = match (q.pop_front(), q.pop_front()) {
                            (Some(l), Some(r)) => (l, r),
                            _ => {
                                UNDERRUNS.fetch_add(1, Ordering::Relaxed);
                                (0.0, 0.0)
                            }
                        };
                        frac -= 1.0;
                    }
                    let (l, r) = dsp.process(cur.0 + (nxt.0 - cur.0) * frac, cur.1 + (nxt.1 - cur.1) * frac, &p);
                    frac += ratio;
                    if spec {
                        mono.push((l + r) * 0.5);
                    }
                    f[0] = l;
                    if co > 1 {
                        f[1] = r;
                        f[2..].fill(0.0);
                    }
                }
                DEPTH.store(q.len() / 2, Ordering::Relaxed);
                drop(q);
                if let (true, Ok(mut t)) = (spec, tap.try_lock()) {
                    t.1.extend(mono.iter().copied());
                    while t.1.len() > 8192 {
                        t.1.pop_front();
                    }
                }
            },
            move |_| e.store(true, Ordering::Relaxed),
            None,
        )
        .map_err(|e| e.to_string())?;
    sin.play().map_err(|e| e.to_string())?;
    sout.play().map_err(|e| e.to_string())?;
    Ok((sin, sout))
}

/// Magnitude spectrum of the last 4096 samples, `n` log-spaced bands from 40 Hz to 16 kHz, each 0..1 (-70..0 dB).
pub fn spectrum(samples: &[f32], sr: f32, n: usize) -> Vec<f32> {
    const N: usize = 4096;
    if samples.len() < N || sr <= 0.0 {
        return vec![0.0; n];
    }
    let x = &samples[samples.len() - N..];
    let (mut re, mut im): (Vec<f32>, Vec<f32>) = (x.iter().enumerate().map(|(i, v)| v * (0.5 - 0.5 * (2.0 * PI * i as f32 / N as f32).cos())).collect(), vec![0.0; N]);
    // iterative radix-2 FFT
    let mut j = 0;
    for i in 1..N {
        let mut bit = N >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= N {
        let ang = -2.0 * PI / len as f32;
        for s in (0..N).step_by(len) {
            for k in 0..len / 2 {
                let (wr, wi) = ((ang * k as f32).cos(), (ang * k as f32).sin());
                let (a, b) = (s + k, s + k + len / 2);
                let (tr, ti) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
    let hz = |bin: usize| bin as f32 * sr / N as f32;
    (0..n)
        .map(|b| {
            let (f0, f1) = (40.0 * (16000.0f32 / 40.0).powf(b as f32 / n as f32), 40.0 * (16000.0f32 / 40.0).powf((b + 1) as f32 / n as f32));
            let mag = |i: usize| (re[i] * re[i] + im[i] * im[i]).sqrt() / (N as f32 / 4.0);
            let mut m = (1..N / 2).filter(|&i| hz(i) >= f0 && hz(i) < f1).map(mag).fold(0.0f32, f32::max);
            if m == 0.0 {
                // band narrower than one FFT bin (low end): interpolate between the two bins around its centre, no empty bar
                let pos = (f0 * f1).sqrt() * N as f32 / sr;
                let (i0, fr) = (pos.floor() as usize, pos.fract());
                m = mag(i0.clamp(1, N / 2 - 1)) * (1.0 - fr) + mag((i0 + 1).clamp(1, N / 2 - 1)) * fr;
            }
            ((20.0 * m.max(1e-6).log10() + 70.0) / 70.0).clamp(0.0, 1.0)
        })
        .collect()
}

pub fn test_name(k: usize) -> &'static str {
    [
        tr("kick + basse grave", "kick + deep bass"),
        tr("bruits et pings gauche/droite", "noise and left/right pings"),
        tr("charleston (aigus)", "hi-hat (treble)"),
        tr("notes fortes puis faibles", "loud then quiet notes"),
        tr("son très fort saturé", "very loud, saturated sound"),
        tr("claquements secs (ambiance)", "dry claps (ambience)"),
    ][k]
}

/// 2 s of synthetic test sound for effect `kind` (same order as TEST_NAMES). Generated in code: no file, no licence.
fn test_clip(kind: usize, sr: f32) -> Vec<(f32, f32)> {
    let mut seed = 12345u32;
    let mut rnd = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 8388608.0 - 1.0
    };
    let (mut ph, mut prev) = (0.0f32, 0.0f32);
    (0..(sr * 2.0) as usize)
        .map(|i| {
            let t = i as f32 / sr;
            match kind {
                0 => {
                    let p = t % 0.5;
                    ph += 2.0 * PI * (45.0 + 60.0 * (-p * 18.0).exp()) / sr;
                    let s = 0.8 * (-p * 7.0).exp() * ph.sin();
                    (s, s)
                }
                1 => {
                    let p = t % 0.5;
                    let ping = 0.4 * (-p * 8.0).exp() * (2.0 * PI * 1200.0 * t).sin();
                    let left = (t % 1.0) < 0.5;
                    (rnd() * 0.12 + if left { ping } else { 0.0 }, rnd() * 0.12 + if left { 0.0 } else { ping })
                }
                2 => {
                    let n = rnd();
                    let s = 0.5 * (-(t % 0.25) * 30.0).exp() * (n - prev);
                    prev = n;
                    (s, s)
                }
                3 => {
                    let amp = if t % 1.0 < 0.5 { 0.7 } else { 0.07 };
                    let s = amp * (2.0 * PI * 330.0 * t).sin();
                    (s, s)
                }
                5 => {
                    let p = t % 0.8;
                    let s = if p < 0.03 { 0.6 * rnd() * (1.0 - p / 0.03) } else { 0.0 };
                    (s, s)
                }
                _ => {
                    let s = 0.88 * (0.55 * (2.0 * PI * 220.0 * t).sin() + 0.4 * (2.0 * PI * 440.0 * t).sin() + 0.15 * (2.0 * PI * 660.0 * t).sin());
                    (s, s)
                }
            }
        })
        .collect()
}

/// Plays the test clip in a loop on the default output (the virtual device when the engine is on, so it goes through the effects).
pub fn test_stream(kind: usize) -> Result<Stream, String> {
    let dev = cpal::default_host().default_output_device().ok_or(tr("Aucune sortie par défaut", "No default output"))?;
    let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
    if cfg.sample_format() != SampleFormat::F32 {
        return Err(tr("Format audio non géré (float32 requis)", "Unsupported audio format (float32 required)").into());
    }
    let (clip, ch, mut i) = (test_clip(kind, cfg.sample_rate().0 as f32), cfg.channels() as usize, 0usize);
    let s = dev
        .build_output_stream(
            &cfg.config(),
            move |d: &mut [f32], _| {
                for f in d.chunks_mut(ch) {
                    let (l, r) = clip[i];
                    i = (i + 1) % clip.len();
                    f[0] = l;
                    if ch > 1 {
                        f[1] = r;
                        f[2..].fill(0.0);
                    }
                }
            },
            |_| {},
            None,
        )
        .map_err(|e| e.to_string())?;
    s.play().map_err(|e| e.to_string())?;
    Ok(s)
}

/// Normalised biquad coefficients [b0, b1, b2, a1, a2].
type Coef = [f32; 5];

fn norm(b: [f32; 3], a: [f32; 3]) -> Coef {
    [b[0] / a[0], b[1] / a[0], b[2] / a[0], a[1] / a[0], a[2] / a[0]]
}

fn peaking(f: f32, db: f32, q: f32, sr: f32) -> Coef {
    let a = 10f32.powf(db / 40.0);
    let w = 2.0 * PI * f / sr;
    let (s, c) = w.sin_cos();
    let al = s / (2.0 * q);
    norm([1.0 + al * a, -2.0 * c, 1.0 - al * a], [1.0 + al / a, -2.0 * c, 1.0 - al / a])
}

fn shelf(f: f32, db: f32, sr: f32, high: bool) -> Coef {
    let a = 10f32.powf(db / 40.0);
    let w = 2.0 * PI * f / sr;
    let (s, c) = w.sin_cos();
    let t = 2.0 * a.sqrt() * (s / 2.0 * 2f32.sqrt());
    if high {
        norm(
            [a * ((a + 1.0) + (a - 1.0) * c + t), -2.0 * a * ((a - 1.0) + (a + 1.0) * c), a * ((a + 1.0) + (a - 1.0) * c - t)],
            [(a + 1.0) - (a - 1.0) * c + t, 2.0 * ((a - 1.0) - (a + 1.0) * c), (a + 1.0) - (a - 1.0) * c - t],
        )
    } else {
        norm(
            [a * ((a + 1.0) - (a - 1.0) * c + t), 2.0 * a * ((a - 1.0) - (a + 1.0) * c), a * ((a + 1.0) - (a - 1.0) * c - t)],
            [(a + 1.0) + (a - 1.0) * c + t, -2.0 * ((a - 1.0) + (a + 1.0) * c), (a + 1.0) + (a - 1.0) * c - t],
        )
    }
}

/// Freeverb-style reverb (4 combs + 2 allpasses per channel), used for the "Ambiance" slider.
struct Comb {
    buf: Vec<f32>,
    i: usize,
    store: f32,
}
impl Comb {
    fn new(n: usize) -> Self {
        Comb { buf: vec![0.0; n.max(1)], i: 0, store: 0.0 }
    }
    fn run(&mut self, x: f32) -> f32 {
        let o = self.buf[self.i];
        self.store = o * 0.8 + self.store * 0.2; // damping
        self.buf[self.i] = x + self.store * 0.84; // feedback
        self.i = (self.i + 1) % self.buf.len();
        o
    }
}
struct Allpass {
    buf: Vec<f32>,
    i: usize,
}
impl Allpass {
    fn new(n: usize) -> Self {
        Allpass { buf: vec![0.0; n.max(1)], i: 0 }
    }
    fn run(&mut self, x: f32) -> f32 {
        let b = self.buf[self.i];
        self.buf[self.i] = x + b * 0.5;
        self.i = (self.i + 1) % self.buf.len();
        b - x
    }
}
struct Reverb {
    combs: [Vec<Comb>; 2],
    aps: [Vec<Allpass>; 2],
}
impl Reverb {
    fn new(sr: f32) -> Self {
        let k = sr / 44100.0;
        let mk = |spread: usize| {
            (
                [1116usize, 1188, 1277, 1356].iter().map(|n| Comb::new((*n + spread) * k as usize + ((*n + spread) as f32 * (k - k.floor())) as usize)).collect::<Vec<_>>(),
                [556usize, 441].iter().map(|n| Allpass::new(((*n + spread) as f32 * k) as usize)).collect::<Vec<_>>(),
            )
        };
        let (c0, a0) = mk(0);
        let (c1, a1) = mk(23);
        Reverb { combs: [c0, c1], aps: [a0, a1] }
    }
    fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        let inp = (l + r) * 0.5 * 0.15;
        let mut out = [0.0f32; 2];
        for ch in 0..2 {
            let mut y: f32 = self.combs[ch].iter_mut().map(|c| c.run(inp)).sum();
            for a in self.aps[ch].iter_mut() {
                y = a.run(y);
            }
            out[ch] = y;
        }
        (out[0], out[1])
    }
}

struct Dsp {
    sr: f32,
    last: Option<Params>,
    coefs: Vec<Coef>,
    z: [Vec<[f32; 2]>; 2],
    env: f32,
    mg: f32, // mute fade gain
    rev: Reverb,
}

impl Dsp {
    fn new(sr: f32) -> Self {
        Dsp { sr, last: None, coefs: vec![], z: [vec![], vec![]], env: 0.0, mg: 1.0, rev: Reverb::new(sr) }
    }

    fn update(&mut self, p: &Params) {
        if self.last.as_ref() == Some(p) {
            return;
        }
        // Bands near or above half the sample rate make unstable filters (8/16/24 kHz outputs: Bluetooth hands-free).
        let top = self.sr * 0.45;
        let mut c: Vec<Coef> = (0..BANDS).filter(|&i| p.gains[i].abs() > 0.05 && FREQS[i] < top).map(|i| peaking(FREQS[i], p.gains[i], p.q[i].clamp(0.3, 6.0), self.sr)).collect();
        if p.bass > 0.0 {
            c.push(shelf(120.0, p.bass * 1.2, self.sr, false));
        }
        if p.clarity > 0.0 && 6000.0 < top {
            c.push(shelf(6000.0, p.clarity, self.sr, true));
        }
        if c.len() != self.coefs.len() {
            self.z = [vec![[0.0; 2]; c.len()], vec![[0.0; 2]; c.len()]];
        }
        self.coefs = c;
        self.last = Some(p.clone());
    }

    fn process(&mut self, l: f32, r: f32, p: &Params) -> (f32, f32) {
        let mut x = if p.mono { [(l + r) * 0.5; 2] } else { [l, r] };
        for ch in 0..2 {
            for (c, z) in self.coefs.iter().zip(self.z[ch].iter_mut()) {
                let y = c[0] * x[ch] + z[0];
                z[0] = c[1] * x[ch] - c[3] * y + z[1];
                z[1] = c[2] * x[ch] - c[4] * y;
                x[ch] = y;
            }
        }
        if !(x[0].is_finite() && x[1].is_finite()) {
            // one bad sample would stay in the filters and silence the output for good
            self.z.iter_mut().flatten().for_each(|z| *z = [0.0; 2]);
            x = [0.0; 2];
        }
        if p.surround > 0.0 {
            let (m, s) = ((x[0] + x[1]) / 2.0, (x[0] - x[1]) / 2.0 * (1.0 + 0.14 * p.surround));
            x = [m + s, m - s];
        }
        let g = p.gain.max(0.0);
        x = [x[0] * g, x[1] * g];
        if p.ambience > 0.0 {
            let (rl, rr) = self.rev.run(x[0], x[1]);
            let w = p.ambience / 10.0 * 0.6;
            x = [x[0] + rl * w, x[1] + rr * w];
        }
        if p.comp > 0.0 {
            let a = p.comp / 10.0;
            let lvl = x[0].abs().max(x[1].abs());
            self.env += (lvl - self.env) * if lvl > self.env { 0.01 } else { 0.0005 };
            let thr = 0.35;
            if self.env > thr {
                let k = (thr + (self.env - thr) * (1.0 - 0.75 * a)) / self.env;
                x = [x[0] * k, x[1] * k];
            }
            // makeup gain at all levels (a jump at the threshold would be audible)
            let m = 1.0 + 0.5 * a;
            x = [x[0] * m, x[1] * m];
        }
        if p.balance != 0.0 {
            // attenuate the side we move away from; the other side stays at full level
            x = [x[0] * (1.0 - p.balance).min(1.0), x[1] * (1.0 + p.balance).min(1.0)];
        }
        self.mg += (if p.mute { 0.0 } else { 1.0 } - self.mg) * 0.002; // ~10 ms fade
        x = [x[0] * self.mg, x[1] * self.mg];
        // soft limiter above 0.8, otherwise hard clip at full scale
        let lim = |v: f32| if p.limiter && v.abs() > 0.8 { v.signum() * (0.8 + 0.2 * ((v.abs() - 0.8) / 0.2).tanh()) } else { v.clamp(-1.0, 1.0) };
        (lim(x[0]), lim(x[1]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Manuel : construit les flux virtuel -> Realtek sans toucher à la sortie par défaut. `cargo test live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_build() {
        let (i, o) = ("CABLE Input (VB-Audio Virtual Cable)", "Haut-parleurs (Realtek(R) Audio)");
        for n in [i, o] {
            let c = find(n).unwrap().default_output_config().unwrap();
            println!("{n}: {:?} {}Hz {}ch", c.sample_format(), c.sample_rate().0, c.channels());
        }
        let err = Arc::new(AtomicBool::new(false));
        let s = build(i, o, Default::default(), err.clone(), Default::default());
        println!("build ok = {}", s.is_ok());
        if let Err(e) = &s { println!("ERR {e}"); }
        std::thread::sleep(std::time::Duration::from_secs(2));
        println!("stream error flag = {}", err.load(Ordering::Relaxed));
        assert!(s.is_ok());
    }
    // Manuel : latence du moteur. Un son faible est joué dans CABLE Input, le moteur le relit vers la sortie `out`.
    // `cargo test latency_probe -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn latency_probe() {
        let (i, o) = ("CABLE Input (VB-Audio Virtual Cable)", "3 - ASUS VP249 (AMD High Definition Audio Device)");
        for n in [i, o] {
            let c = find(n).unwrap().default_output_config().unwrap();
            println!("{n}: {}Hz {}ch buffer={:?}", c.sample_rate().0, c.channels(), c.buffer_size());
        }
        let err = Arc::new(AtomicBool::new(false));
        let eng = build(i, o, Arc::new(Mutex::new(Params { gain: 1.0, ..Default::default() })), err, Default::default()).unwrap();
        let dev = find(i).unwrap();
        let cfg = dev.default_output_config().unwrap();
        let (sr, ch) = (cfg.sample_rate().0 as f32, cfg.channels() as usize);
        let mut t = 0f32;
        let tone = dev.build_output_stream(&cfg.config(), move |d: &mut [f32], _| {
            for f in d.chunks_mut(ch) { let v = 0.02 * (2.0 * PI * 440.0 * t).sin(); t += 1.0 / sr; f.fill(v); }
        }, |_| {}, None).unwrap();
        tone.play().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let mut v = vec![];
        for _ in 0..200 { std::thread::sleep(std::time::Duration::from_millis(20)); v.push(DEPTH.load(Ordering::Relaxed) as f32 / sr * 1000.0); }
        let avg = v.iter().sum::<f32>() / v.len() as f32;
        println!("queue depth ms: avg {avg:.1}  min {:.1}  max {:.1}", v.iter().cloned().fold(f32::MAX, f32::min), v.iter().cloned().fold(0.0, f32::max));
        println!("underrun frames in 5 s: {}", UNDERRUNS.load(Ordering::Relaxed));
        drop(eng);
    }
    // Manuel : coût CPU du DSP (tous effets actifs). `cargo test --release dsp_bench -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn dsp_bench() {
        let mut d = Dsp::new(48000.0);
        let p = Params { gains: [3.0; BANDS], bass: 5.0, clarity: 5.0, surround: 5.0, comp: 5.0, ambience: 5.0, limiter: true, gain: 1.2, ..Default::default() };
        d.update(&p);
        let n = 48000 * 10;
        let t = std::time::Instant::now();
        let mut acc = 0.0f32;
        for i in 0..n { let x = (i as f32 * 0.05).sin() * 0.3; let (l, r) = d.process(x, -x, &p); acc += l + r; }
        let el = t.elapsed().as_secs_f64();
        println!("DSP: {:.0} ns/frame, {:.3}% of one core at 48 kHz (acc {acc})", el / n as f64 * 1e9, el / 10.0 * 100.0);
    }
    // Manuel : latence de bout en bout. Joue des salves de bruit sur PROBE_RENDER et les retrouve (corrélation) dans la
    // capture loopback de PROBE_CAPTURE. Faire une mesure de référence (même appareil des deux côtés) et la soustraire.
    // `PROBE_RENDER=".." PROBE_CAPTURE=".." cargo test --release e2e_latency -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn e2e_latency() {
        use std::time::Instant;
        let (rn, cn) = (std::env::var("PROBE_RENDER").unwrap(), std::env::var("PROBE_CAPTURE").unwrap());
        let (dr, dc) = (find(&rn).unwrap(), find(&cn).unwrap());
        let (cr, cc) = (dr.default_output_config().unwrap(), dc.default_output_config().unwrap());
        let (sr, chr, chc) = (cr.sample_rate().0 as usize, cr.channels() as usize, cc.channels() as usize);
        assert_eq!(sr, cc.sample_rate().0 as usize, "same rate required");
        let mut seed = 7u32;
        let burst: Vec<f32> = (0..1024).map(|_| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); ((seed >> 8) as f32 / 8388608.0 - 1.0) * 0.25 }).collect();
        let t0 = Instant::now();
        let emits: Arc<Mutex<Vec<f64>>> = Default::default();
        let (em, b2) = (emits.clone(), burst.clone());
        let mut n = 0usize;
        let rs = dr.build_output_stream(&cr.config(), move |d: &mut [f32], _| {
            let cb = t0.elapsed().as_secs_f64();
            for (i, f) in d.chunks_mut(chr).enumerate() {
                let pos = n % sr;
                if pos == 0 { em.lock().unwrap().push(cb + i as f64 / sr as f64); }
                f.fill(if pos < b2.len() { b2[pos] } else { 0.0 });
                n += 1;
            }
        }, |_| {}, None).unwrap();
        let cap: Arc<Mutex<(Vec<f32>, Vec<f64>)>> = Default::default();
        let cp = cap.clone();
        let cs = dc.build_input_stream(&cc.config(), move |d: &[f32], _| {
            let cb = t0.elapsed().as_secs_f64();
            let frames = d.len() / chc;
            let mut g = cp.lock().unwrap();
            for (i, f) in d.chunks(chc).enumerate() { g.0.push(f[0]); g.1.push(cb - (frames - i) as f64 / sr as f64); }
        }, |_| {}, None).unwrap();
        cs.play().unwrap();
        rs.play().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(7));
        drop(rs);
        drop(cs);
        let (x, tx) = cap.lock().unwrap().clone();
        let em = emits.lock().unwrap().clone();
        let mut lat = vec![];
        for e in em.iter().skip(2).take(4) {
            let i0 = tx.partition_point(|t| t < e);
            let i1 = (i0 + sr * 8 / 10).min(x.len().saturating_sub(burst.len()));
            let best = (i0..i1).map(|i| (i, burst.iter().zip(&x[i..]).map(|(a, b)| a * b).sum::<f32>())).max_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
            if let Some((i, c)) = best { lat.push((tx[i] - e) * 1000.0); println!("burst at {e:.2}s: {:.1} ms (corr {c:.2})", lat.last().unwrap()); }
        }
        lat.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("MEDIAN {rn} -> {cn}: {:.1} ms", lat[lat.len() / 2]);
    }
    // Manuel : joue un signal de test 45 s sur la sortie par défaut (charge reproductible pour mesurer le CPU).
    #[test]
    #[ignore]
    fn play_load() {
        let _s = test_stream(1).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(45));
    }
    #[test]
    fn eq_is_stable_at_every_sample_rate() {
        for sr in [8000.0, 16000.0, 24000.0, 32000.0, 44100.0, 48000.0, 96000.0] {
            for db in [6.0, -6.0, 12.0] {
                let mut d = Dsp::new(sr);
                let p = Params { gains: [db; BANDS], bass: 10.0, clarity: 10.0, gain: 1.0, ..Default::default() };
                d.update(&p);
                for i in 0..sr as usize {
                    let (l, _) = d.process((i as f32 * 0.3).sin() * 0.5, 0.1, &p);
                    assert!(l.is_finite(), "{sr} Hz {db} dB");
                }
                let tail = (0..sr as usize).map(|_| d.process(0.0, 0.0, &p).0).last().unwrap();
                assert!(tail.abs() < 1e-3, "{sr} Hz {db} dB does not settle: {tail}");
                assert!(d.z.iter().flatten().flatten().all(|v| v.is_finite()));
            }
        }
    }
    #[test]
    fn an_engine_that_cannot_start_reports_it() {
        let wait = || std::thread::sleep(std::time::Duration::from_millis(6000));
        let e = Engine::start();
        *e.target.lock().unwrap() = Some(("no such device".into(), "no such device".into()));
        wait();
        assert!(e.failed.load(Ordering::Relaxed));
        *e.target.lock().unwrap() = None;
        wait();
        assert!(!e.failed.load(Ordering::Relaxed));
    }
    #[test]
    fn a_bad_sample_does_not_silence_the_output() {
        let mut d = Dsp::new(48000.0);
        let p = Params { gains: [3.0; BANDS], gain: 1.0, ..Default::default() };
        d.update(&p);
        d.process(f32::NAN, 0.0, &p);
        let peak = (0..4800).map(|i| d.process((i as f32 * 0.1).sin() * 0.3, 0.0, &p).0.abs()).fold(0.0, f32::max);
        assert!(peak > 0.1, "{peak}");
    }
    #[test]
    fn balance_and_mono() {
        let mut d = Dsp::new(48000.0);
        let mut p = Params { gain: 1.0, balance: 1.0, ..Default::default() };
        d.update(&p);
        let (l, r) = d.process(0.5, 0.5, &p);
        assert!(l.abs() < 1e-6 && (r - 0.5).abs() < 1e-6, "full right: {l} {r}");
        p.balance = -0.5;
        let (l, r) = d.process(0.5, 0.5, &p);
        assert!((l - 0.5).abs() < 1e-6 && (r - 0.25).abs() < 1e-6, "half left: {l} {r}");
        p = Params { gain: 1.0, mono: true, ..Default::default() };
        d.update(&p);
        let (l, r) = d.process(0.8, 0.2, &p);
        assert!((l - 0.5).abs() < 1e-6 && (r - 0.5).abs() < 1e-6, "mono: {l} {r}");
    }
    #[test]
    fn mute_fades_to_silence_and_back() {
        let mut d = Dsp::new(48000.0);
        let mut p = Params { gain: 1.0, ..Default::default() };
        d.update(&p);
        p.mute = true;
        d.update(&p);
        let last = (0..4800).map(|_| d.process(0.5, 0.5, &p).0).last().unwrap();
        assert!(last.abs() < 1e-3, "still audible: {last}");
        p.mute = false;
        d.update(&p);
        let back = (0..4800).map(|_| d.process(0.5, 0.5, &p).0).last().unwrap();
        assert!((back - 0.5).abs() < 0.01, "not restored: {back}");
    }
    #[test]
    fn spectrum_has_no_empty_band() {
        // broadband noise must light every band, including the low ones narrower than one FFT bin
        let mut seed = 99u32;
        let x: Vec<f32> = (0..8192).map(|_| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); ((seed >> 8) as f32 / 8388608.0 - 1.0) * 0.3 }).collect();
        for (b, v) in spectrum(&x, 48000.0, 32).iter().enumerate() {
            assert!(*v > 0.2, "band {b} is empty ({v})");
        }
    }
    #[test]
    fn spectrum_peaks_at_the_tone() {
        let sr = 48000.0;
        let x: Vec<f32> = (0..4096).map(|i| 0.5 * (2.0 * PI * 1000.0 * i as f32 / sr).sin()).collect();
        let b = spectrum(&x, sr, 32);
        let top = b.iter().enumerate().max_by(|a, c| a.1.partial_cmp(c.1).unwrap()).unwrap().0;
        // band index of 1 kHz on the 40 Hz..16 kHz log scale
        let want = ((1000.0f32 / 40.0).ln() / (16000.0f32 / 40.0).ln() * 32.0) as usize;
        assert!(top.abs_diff(want) <= 1, "peak band {top}, expected ~{want}");
    }
    #[test]
    fn flat_is_transparent_and_boost_is_louder() {
        let mut d = Dsp::new(48000.0);
        let mut p = Params { gain: 1.0, ..Default::default() };
        d.update(&p);
        assert!((d.process(0.3, -0.3, &p).0 - 0.3).abs() < 1e-6);
        p.gain = 1.5;
        d.update(&p);
        assert!((d.process(0.3, -0.3, &p).0 - 0.45).abs() < 1e-6);
        p.gains[0] = 12.0; // a 62.5 Hz boost must amplify a 62.5 Hz tone
        d.update(&p);
        let peak = (0..9600).map(|i| d.process((2.0 * PI * 62.5 * i as f32 / 48000.0).sin() * 0.1, 0.0, &p).0.abs()).fold(0.0, f32::max);
        assert!(peak > 0.3, "{peak}");
    }
}
