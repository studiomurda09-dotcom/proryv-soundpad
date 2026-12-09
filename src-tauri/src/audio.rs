//! Звуковой движок.
//!
//! Каждый звук играет сразу в два места: в наушники (чтобы слышать себя) и в «CABLE Input» —
//! вход виртуального кабеля VB-CABLE. Всё, что попало в CABLE Input, Windows отдаёт как микрофон
//! «CABLE Output», его и выбирают в Discord и играх. Чтобы голос не пропадал, в тот же кабель
//! подмешивается настоящий микрофон.
//!
//! Потоки открываются, только когда нужны: наушники — пока играет звук (и пару секунд после),
//! кабель с микрофоном — пока включён проброс голоса. Так Windows не держит лишние устройства
//! и спокойно уходит в сон.

use crate::decode::{self, Clip};
use crate::settings::{db_gain, Settings};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, Host, SampleFormat, SizedSample, Stream, StreamConfig};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

pub const PHONES: usize = 0;
pub const CABLE: usize = 1;

/// Сколько держать наушники открытыми после последнего звука.
const OUT_LINGER: Duration = Duration::from_secs(4);
/// Как часто проверять, не сменилось ли устройство по умолчанию и не появился ли кабель.
const SCAN_EVERY: Duration = Duration::from_secs(3);
/// Сколько памяти держать под уже прочитанные звуки, чтобы частые не читать с диска заново.
const CACHE_BYTES: usize = 32 * 1024 * 1024;

/* ------------------------------------------------------------ устройства */

fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// «CABLE Input (VB-Audio Virtual Cable)» — сюда пишем звук.
pub fn is_cable_render(name: &str) -> bool {
    let n = lower(name);
    n.contains("cable input") && n.contains("vb-audio")
}

/// «CABLE Output (VB-Audio Virtual Cable)» — это микрофон для Discord, не настоящий.
pub fn is_cable_capture(name: &str) -> bool {
    let n = lower(name);
    n.contains("cable output") && n.contains("vb-audio")
}

fn named(devs: impl Iterator<Item = Device>) -> Vec<(String, Device)> {
    devs.filter_map(|d| d.name().ok().map(|n| (n, d))).collect()
}

fn outputs(host: &Host) -> Vec<(String, Device)> {
    host.output_devices().map(named).unwrap_or_default()
}

fn inputs(host: &Host) -> Vec<(String, Device)> {
    host.input_devices().map(named).unwrap_or_default()
}

fn find_cable(host: &Host) -> Option<(String, Device)> {
    outputs(host).into_iter().find(|(n, _)| is_cable_render(n))
}

/// Наушники: выбранные, иначе устройство Windows по умолчанию — но никогда не сам кабель.
fn pick_out(host: &Host, want: &str) -> Option<(String, Device)> {
    let all: Vec<_> = outputs(host).into_iter().filter(|(n, _)| !is_cable_render(n)).collect();
    if !want.is_empty() {
        if let Some(i) = all.iter().position(|(n, _)| n == want) {
            return all.into_iter().nth(i);
        }
    }
    let def = host.default_output_device().and_then(|d| d.name().ok()).unwrap_or_default();
    let i = all.iter().position(|(n, _)| *n == def).unwrap_or(0);
    all.into_iter().nth(i)
}

/// Настоящий микрофон: выбранный, иначе по умолчанию. «CABLE Output» не берём — иначе звук пойдёт по кругу.
fn pick_mic(host: &Host, want: &str) -> Option<(String, Device)> {
    let all: Vec<_> = inputs(host).into_iter().filter(|(n, _)| !is_cable_capture(n)).collect();
    if !want.is_empty() {
        if let Some(i) = all.iter().position(|(n, _)| n == want) {
            return all.into_iter().nth(i);
        }
    }
    let def = host.default_input_device().and_then(|d| d.name().ok()).unwrap_or_default();
    let i = all.iter().position(|(n, _)| *n == def).unwrap_or(0);
    all.into_iter().nth(i)
}

#[derive(Serialize)]
pub struct Devices {
    pub outputs: Vec<String>,
    pub inputs: Vec<String>,
    pub cable: bool,
}

pub fn devices() -> Devices {
    let host = cpal::default_host();
    let outs = outputs(&host);
    Devices {
        cable: outs.iter().any(|(n, _)| is_cable_render(n)),
        outputs: outs.into_iter().map(|(n, _)| n).filter(|n| !is_cable_render(n)).collect(),
        inputs: inputs(&host).into_iter().map(|(n, _)| n).filter(|n| !is_cable_capture(n)).collect(),
    }
}

/* ------------------------------------------------------------ ресемплер */

// Частота файла (чаще 44,1 кГц) и устройства (чаще 48 кГц) обычно разные. Линейная
// интерполяция тут «глушит» звук: срезает верха (−3,5 дБ на 15 кГц) и даёт алиасинг.
// Поэтому — оконный sinc: 64 отсчёта, окно Кайзера, полоса ровная почти до 20 кГц.
// Если частоты совпадают, отсчёты копируются как есть.

const TAPS: usize = 64;
const HALF: i64 = TAPS as i64 / 2;
const PHASES: usize = 256;

struct Kernel {
    /// (PHASES + 1) строк по TAPS коэффициентов: дробная позиция 0..=1 с шагом 1/PHASES.
    rows: Vec<f32>,
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..64 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

impl Kernel {
    /// `cut` — срез как доля от половины частоты исходника.
    fn new(cut: f64) -> Self {
        const BETA: f64 = 8.0;
        let i0b = bessel_i0(BETA);
        let mut rows = Vec::with_capacity((PHASES + 1) * TAPS);
        for p in 0..=PHASES {
            let frac = p as f64 / PHASES as f64;
            let row: Vec<f64> = (0..TAPS)
                .map(|k| {
                    let t = (k as i64 - (HALF - 1)) as f64 - frac;
                    let x = t / HALF as f64;
                    let w = if x.abs() >= 1.0 { 0.0 } else { bessel_i0(BETA * (1.0 - x * x).sqrt()) / i0b };
                    let a = std::f64::consts::PI * cut * t;
                    cut * if a == 0.0 { 1.0 } else { a.sin() / a } * w
                })
                .collect();
            // Каждая строка в сумме даёт 1: громкость не «плавает» от позиции.
            let sum: f64 = row.iter().sum();
            rows.extend(row.iter().map(|c| (c / sum) as f32));
        }
        Self { rows }
    }

    fn row(&self, p: usize) -> &[f32] {
        &self.rows[p * TAPS..(p + 1) * TAPS]
    }
}

/// Ядро под отношение частот: при понижении частоты срез опускается, чтобы не было алиасинга.
/// Ядра строятся один раз и только те, что реально нужны (~66 КБ каждое).
fn kernel(out_rate: f64, in_rate: f64) -> &'static Kernel {
    static KERNELS: [OnceLock<Kernel>; 13] = [const { OnceLock::new() }; 13];
    let r = (out_rate / in_rate).min(1.0);
    let i = ((r * 16.0).round() as usize).clamp(4, 16);
    KERNELS[i - 4].get_or_init(|| Kernel::new(i as f64 / 16.0 * 0.97))
}

/* ------------------------------------------------------------ лимитер */

/// Мягкий пиковый лимитер на выходе: пока сигнал не выше 0 дБFS — не трогает его вовсе,
/// а при перегрузе (громкость +дБ, звук поверх голоса) плавно прижимает вместо жёсткой обрезки.
struct Limiter {
    env: f32,
    release: f32,
}

impl Limiter {
    fn new(rate: f64) -> Self {
        Self { env: 1.0, release: 1.0 - (-1.0 / (0.15 * rate)).exp() as f32 }
    }

    fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let peak = l.abs().max(r.abs());
        let want = if peak > 1.0 { 1.0 / peak } else { 1.0 };
        self.env = if want < self.env { want } else { self.env + (want - self.env) * self.release };
        ((l * self.env).clamp(-1.0, 1.0), (r * self.env).clamp(-1.0, 1.0))
    }
}

/* ------------------------------------------------------------ микшер */

struct Voice {
    id: u64,
    clip: Arc<Clip>,
    /// Громкость самого звука (из его настройки в дБ).
    gain: f32,
    /// Позиция в кадрах исходника — своя у наушников и у кабеля: у них может быть разная частота.
    pos: [f64; 2],
    done: [bool; 2],
}

#[derive(Default)]
struct MicBuf {
    q: VecDeque<f32>,
    rate: u32,
    pos: f64,
    primed: bool,
}

#[derive(Default)]
pub struct Shared {
    voices: Mutex<Vec<Voice>>,
    /// Громкость как биты f32: наушники и кабель.
    gain: [AtomicU32; 2],
    mic: Mutex<MicBuf>,
    mic_on: AtomicBool,
    broken: AtomicBool,
}

impl Shared {
    fn set_gains(&self, s: &Settings) {
        self.gain[PHONES].store(db_gain(s.self_db).to_bits(), Relaxed);
        self.gain[CABLE].store(db_gain(s.mic_db).to_bits(), Relaxed);
    }

    /// Подмешивает звуки в стерео-буфер `out` (L, R, L, R…) для устройства с частотой `rate`.
    fn mix_voices(&self, t: usize, rate: f64, out: &mut [f32]) {
        let dev = f32::from_bits(self.gain[t].load(Relaxed));
        let Ok(mut vs) = self.voices.lock() else { return };
        for v in vs.iter_mut().filter(|v| !v.done[t]) {
            let g = dev * v.gain / 32768.0;
            let (d, n) = (&v.clip.data, v.clip.frames());
            if v.clip.rate as f64 == rate {
                // Частоты совпали — без пересчёта, отсчёт в отсчёт.
                let mut i = v.pos[t] as usize;
                for o in out.chunks_exact_mut(2) {
                    if i >= n {
                        v.done[t] = true;
                        break;
                    }
                    o[0] += d[2 * i] as f32 * g;
                    o[1] += d[2 * i + 1] as f32 * g;
                    i += 1;
                }
                v.pos[t] = i as f64;
                continue;
            }
            let step = v.clip.rate as f64 / rate;
            let k = kernel(rate, v.clip.rate as f64);
            let mut pos = v.pos[t];
            for o in out.chunks_exact_mut(2) {
                let i = pos as usize;
                if i >= n {
                    v.done[t] = true;
                    break;
                }
                let fp = (pos - i as f64) * PHASES as f64;
                let p = (fp as usize).min(PHASES - 1);
                let a = (fp - p as f64) as f32;
                let (r0, r1) = (k.row(p), k.row(p + 1));
                let coef: [f32; TAPS] = std::array::from_fn(|j| r0[j] + (r1[j] - r0[j]) * a);
                let base = i as i64 - (HALF - 1);
                let (mut l, mut r) = (0f32, 0f32);
                if base >= 0 && base as usize + TAPS <= n {
                    // Обычный случай — окно целиком внутри звука, без проверок.
                    let w = &d[2 * base as usize..2 * (base as usize + TAPS)];
                    for (c, f) in coef.iter().zip(w.chunks_exact(2)) {
                        l += f[0] as f32 * c;
                        r += f[1] as f32 * c;
                    }
                } else {
                    for (j, c) in coef.iter().enumerate() {
                        let idx = base + j as i64;
                        if (0..n as i64).contains(&idx) {
                            l += d[2 * idx as usize] as f32 * c;
                            r += d[2 * idx as usize + 1] as f32 * c;
                        }
                    }
                }
                o[0] += l * g;
                o[1] += r * g;
                pos += step;
            }
            v.pos[t] = pos;
        }
    }

    /// Голос с микрофона — в кабель. Буфер выравниваем, чтобы задержка не копилась.
    fn mix_mic(&self, rate: f64, out: &mut [f32]) {
        if !self.mic_on.load(Relaxed) {
            return;
        }
        let Ok(mut m) = self.mic.lock() else { return };
        if m.rate == 0 {
            return;
        }
        let mr = m.rate as usize;
        let step = m.rate as f64 / rate;
        let frames = out.len() / 2;
        // Больше ~150 мс накопилось (часы устройств расходятся) — догоняем до 30 мс.
        if m.q.len() > mr * 3 / 20 {
            let cut = m.q.len() - mr * 3 / 100;
            m.q.drain(..cut);
            m.pos = 0.0;
        }
        if !m.primed {
            if m.q.len() < mr / 50 + (frames as f64 * step) as usize {
                return;
            }
            m.primed = true;
        }
        let mut pos = m.pos;
        for o in out.chunks_exact_mut(2) {
            let i = pos as usize;
            if i + 1 >= m.q.len() {
                m.primed = false;
                break;
            }
            let k = (pos - i as f64) as f32;
            let s = m.q[i] + (m.q[i + 1] - m.q[i]) * k;
            o[0] += s;
            o[1] += s;
            pos += step;
        }
        let used = (pos as usize).min(m.q.len());
        m.q.drain(..used);
        m.pos = pos - used as f64;
    }

    fn push_mic(&self, samples: impl Iterator<Item = f32>) {
        let Ok(mut m) = self.mic.lock() else { return };
        m.q.extend(samples);
        let cap = (m.rate as usize / 2).max(4800);
        if m.q.len() > cap {
            let cut = m.q.len() - cap;
            m.q.drain(..cut);
            m.pos = 0.0;
        }
    }
}

/* ------------------------------------------------------------ потоки cpal */

fn open_out(dev: &Device, t: usize, sh: &Arc<Shared>) -> Result<Stream, String> {
    let sc = dev.default_output_config().map_err(|e| e.to_string())?;
    let fmt = sc.sample_format();
    let cfg: StreamConfig = sc.into();
    let s = match fmt {
        SampleFormat::F32 => build_out::<f32>(dev, &cfg, t, sh),
        SampleFormat::I16 => build_out::<i16>(dev, &cfg, t, sh),
        SampleFormat::I32 => build_out::<i32>(dev, &cfg, t, sh),
        SampleFormat::U16 => build_out::<u16>(dev, &cfg, t, sh),
        f => return Err(format!("формат {f} не поддерживается")),
    }?;
    s.play().map_err(|e| e.to_string())?;
    Ok(s)
}

fn build_out<T: SizedSample + FromSample<f32>>(dev: &Device, cfg: &StreamConfig, t: usize, sh: &Arc<Shared>) -> Result<Stream, String> {
    let ch = cfg.channels as usize;
    let rate = cfg.sample_rate.0 as f64;
    let (sh, sh_err) = (sh.clone(), sh.clone());
    let mut mix: Vec<f32> = Vec::new();
    let mut lim = Limiter::new(rate);
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], _| {
            let frames = data.len() / ch;
            mix.clear();
            mix.resize(frames * 2, 0.0);
            sh.mix_voices(t, rate, &mut mix);
            if t == CABLE {
                sh.mix_mic(rate, &mut mix);
            }
            for (o, m) in data.chunks_exact_mut(ch).zip(mix.chunks_exact(2)) {
                let (l, r) = lim.process(m[0], m[1]);
                if ch == 1 {
                    o[0] = T::from_sample((l + r) * 0.5);
                } else {
                    o[0] = T::from_sample(l);
                    o[1] = T::from_sample(r);
                    for x in &mut o[2..] {
                        *x = T::from_sample(0.0f32);
                    }
                }
            }
        },
        move |_| sh_err.broken.store(true, Relaxed),
        None,
    )
    .map_err(|e| e.to_string())
}

fn open_mic(dev: &Device, sh: &Arc<Shared>) -> Result<Stream, String> {
    let sc = dev.default_input_config().map_err(|e| e.to_string())?;
    let fmt = sc.sample_format();
    let cfg: StreamConfig = sc.into();
    if let Ok(mut m) = sh.mic.lock() {
        *m = MicBuf { rate: cfg.sample_rate.0, ..Default::default() };
    }
    let s = match fmt {
        SampleFormat::F32 => build_in::<f32>(dev, &cfg, sh),
        SampleFormat::I16 => build_in::<i16>(dev, &cfg, sh),
        SampleFormat::I32 => build_in::<i32>(dev, &cfg, sh),
        SampleFormat::U16 => build_in::<u16>(dev, &cfg, sh),
        f => return Err(format!("формат {f} не поддерживается")),
    }?;
    s.play().map_err(|e| e.to_string())?;
    Ok(s)
}

fn build_in<T: SizedSample>(dev: &Device, cfg: &StreamConfig, sh: &Arc<Shared>) -> Result<Stream, String>
where
    f32: FromSample<T>,
{
    let ch = cfg.channels as usize;
    let (sh, sh_err) = (sh.clone(), sh.clone());
    dev.build_input_stream(
        cfg,
        move |data: &[T], _| {
            // Многоканальный микрофон сводим в моно.
            let k = 1.0 / ch as f32;
            sh.push_mic(data.chunks_exact(ch).map(|f| f.iter().map(|&x| <f32 as FromSample<T>>::from_sample_(x)).sum::<f32>() * k));
        },
        move |_| sh_err.broken.store(true, Relaxed),
        None,
    )
    .map_err(|e| e.to_string())
}

/* ------------------------------------------------------------ управление */

#[derive(Serialize, Clone, Default, PartialEq, Debug)]
pub struct Status {
    /// VB-CABLE установлен.
    pub cable: bool,
    /// Наушники и микрофон, которые сейчас используются (или будут при следующем звуке).
    pub out: String,
    pub mic: String,
    /// Голос сейчас идёт в кабель.
    pub voice_live: bool,
    pub error: String,
}

#[derive(Clone, PartialEq, Default)]
struct Cfg {
    out_device: String,
    mic_device: String,
    passthrough: bool,
}

enum Cmd {
    Play(u64, PathBuf, f32),
    Config(Cfg),
    Forget(u64),
    Rescan,
}

pub struct Audio {
    shared: Arc<Shared>,
    tx: Sender<Cmd>,
    status: Arc<Mutex<Status>>,
}

fn cfg_of(s: &Settings) -> Cfg {
    Cfg { out_device: s.out_device.clone(), mic_device: s.mic_device.clone(), passthrough: s.mic_passthrough }
}

impl Audio {
    pub fn start(app: AppHandle, s: &Settings) -> Self {
        let shared = Arc::new(Shared::default());
        shared.set_gains(s);
        let status = Arc::new(Mutex::new(Status::default()));
        let (tx, rx) = mpsc::channel();
        let (sh, st, cfg) = (shared.clone(), status.clone(), cfg_of(s));
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || Engine::new(app, sh, st, cfg).run(rx))
            .expect("audio thread");
        Self { shared, tx, status }
    }

    /// `gain_db` — громкость самого звука.
    pub fn play(&self, id: u64, path: PathBuf, gain_db: f32) {
        let _ = self.tx.send(Cmd::Play(id, path, db_gain(gain_db)));
    }

    /// Громкость звука поменяли, пока он играет, — слышно сразу.
    pub fn set_gain(&self, id: u64, gain_db: f32) {
        if let Ok(mut vs) = self.shared.voices.lock() {
            vs.iter_mut().filter(|v| v.id == id).for_each(|v| v.gain = db_gain(gain_db));
        }
    }

    pub fn stop(&self, id: u64) {
        if let Ok(mut v) = self.shared.voices.lock() {
            v.retain(|v| v.id != id);
        }
    }

    pub fn stop_all(&self) {
        if let Ok(mut v) = self.shared.voices.lock() {
            v.clear();
        }
    }

    pub fn apply(&self, s: &Settings) {
        self.shared.set_gains(s);
        let _ = self.tx.send(Cmd::Config(cfg_of(s)));
    }

    pub fn forget(&self, id: u64) {
        self.stop(id);
        let _ = self.tx.send(Cmd::Forget(id));
    }

    pub fn rescan(&self) {
        let _ = self.tx.send(Cmd::Rescan);
    }

    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn playing(&self) -> Vec<u64> {
        self.shared.voices.lock().map(|v| v.iter().map(|v| v.id).collect()).unwrap_or_default()
    }
}

/// Последние сыгранные звуки в памяти — повторное нажатие играет мгновенно.
#[derive(Default)]
struct Cache {
    map: HashMap<u64, Arc<Clip>>,
    order: VecDeque<u64>,
    bytes: usize,
}

impl Cache {
    fn get(&mut self, id: u64, path: &PathBuf) -> Result<Arc<Clip>, String> {
        if let Some(c) = self.map.get(&id) {
            let c = c.clone();
            self.order.retain(|&x| x != id);
            self.order.push_back(id);
            return Ok(c);
        }
        let c = Arc::new(decode::decode(path)?);
        if c.bytes() <= CACHE_BYTES / 4 {
            self.bytes += c.bytes();
            self.map.insert(id, c.clone());
            self.order.push_back(id);
            while self.bytes > CACHE_BYTES {
                let Some(old) = self.order.pop_front() else { break };
                if let Some(o) = self.map.remove(&old) {
                    self.bytes -= o.bytes();
                }
            }
        }
        Ok(c)
    }

    fn forget(&mut self, id: u64) {
        if let Some(o) = self.map.remove(&id) {
            self.bytes -= o.bytes();
        }
        self.order.retain(|&x| x != id);
    }
}

/// Поток живёт, пока живёт эта структура.
struct Opened<S> {
    _stream: S,
    name: String,
}

struct Engine {
    app: AppHandle,
    sh: Arc<Shared>,
    status: Arc<Mutex<Status>>,
    cfg: Cfg,
    cache: Cache,
    phones: Option<Opened<Stream>>,
    cable: Option<Opened<Stream>>,
    mic: Option<Opened<Stream>>,
    cable_present: bool,
    last_active: Option<Instant>,
    last_scan: Option<Instant>,
    /// После неудачного открытия не долбим устройство каждые 100 мс.
    retry_at: Option<Instant>,
    error: String,
    playing: Vec<u64>,
}

impl Engine {
    fn new(app: AppHandle, sh: Arc<Shared>, status: Arc<Mutex<Status>>, cfg: Cfg) -> Self {
        Self {
            app,
            sh,
            status,
            cfg,
            cache: Cache::default(),
            phones: None,
            cable: None,
            mic: None,
            cable_present: false,
            last_active: None,
            last_scan: None,
            retry_at: None,
            error: String::new(),
            playing: Vec::new(),
        }
    }

    fn run(mut self, rx: mpsc::Receiver<Cmd>) {
        loop {
            let busy = !self.playing.is_empty() || self.sh.voices.lock().map(|v| !v.is_empty()).unwrap_or(false);
            match rx.recv_timeout(Duration::from_millis(if busy { 100 } else { 1000 })) {
                Ok(Cmd::Play(id, path, gain)) => self.play(id, &path, gain),
                Ok(Cmd::Config(c)) => {
                    if c != self.cfg {
                        self.cfg = c;
                        self.close_all();
                    }
                }
                Ok(Cmd::Forget(id)) => self.cache.forget(id),
                Ok(Cmd::Rescan) => self.close_all(),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.tick();
        }
    }

    fn close_all(&mut self) {
        self.mic = None;
        self.sh.mic_on.store(false, Relaxed);
        self.phones = None;
        self.cable = None;
        self.last_scan = None;
        self.retry_at = None;
    }

    fn play(&mut self, id: u64, path: &PathBuf, gain: f32) {
        match self.cache.get(id, path) {
            Ok(clip) => {
                if let Ok(mut vs) = self.sh.voices.lock() {
                    // Повторное нажатие — звук начинается заново.
                    vs.retain(|v| v.id != id);
                    vs.push(Voice { id, clip, gain, pos: [0.0; 2], done: [false; 2] });
                }
                self.last_active = Some(Instant::now());
                self.retry_at = None;
            }
            Err(e) => {
                let _ = self.app.emit("play-error", (id, e));
            }
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.sh.broken.swap(false, Relaxed) {
            // Устройство выдернули или Windows его перезапустила — откроем заново.
            self.close_all();
        }
        let has_voices = self.sh.voices.lock().map(|v| !v.is_empty()).unwrap_or(false);
        if has_voices {
            self.last_active = Some(now);
        }
        let want_out = self.last_active.is_some_and(|t| now - t < OUT_LINGER);
        let want_cable = want_out || self.cfg.passthrough;

        let scan = self.last_scan.is_none_or(|t| now - t >= SCAN_EVERY);
        let can_retry = self.retry_at.is_none_or(|t| now >= t);
        if scan || ((want_out && self.phones.is_none() || want_cable && self.cable.is_none()) && can_retry) {
            self.last_scan = Some(now);
            self.reconcile(want_out, want_cable, now);
        }
        if !want_out {
            self.phones = None;
        }
        if !want_cable {
            self.cable = None;
        }
        if !self.cfg.passthrough || self.cable.is_none() {
            self.mic = None;
        }
        self.sh.mic_on.store(self.mic.is_some(), Relaxed);

        // Если устройства нет, звук на нём считается доигранным.
        let (p, c) = (self.phones.is_none(), self.cable.is_none());
        let ids: Vec<u64> = match self.sh.voices.lock() {
            Ok(mut vs) => {
                for v in vs.iter_mut() {
                    v.done[PHONES] |= p;
                    v.done[CABLE] |= c;
                }
                vs.retain(|v| !(v.done[PHONES] && v.done[CABLE]));
                vs.iter().map(|v| v.id).collect()
            }
            Err(_) => Vec::new(),
        };
        if ids != self.playing {
            self.playing = ids;
            let _ = self.app.emit("playing", &self.playing);
        }
        self.publish();
    }

    /// Сверяет открытые потоки с тем, что нужно сейчас, и с устройствами в системе.
    fn reconcile(&mut self, want_out: bool, want_cable: bool, now: Instant) {
        let host = cpal::default_host();
        let cable = find_cable(&host);
        self.cable_present = cable.is_some();
        let out = pick_out(&host, &self.cfg.out_device);
        let mic = pick_mic(&host, &self.cfg.mic_device);
        let mut errors = Vec::new();

        // Устройство по умолчанию сменилось или выбранное пропало — переоткрываем.
        if self.phones.as_ref().is_some_and(|o| out.as_ref().is_none_or(|(n, _)| *n != o.name)) {
            self.phones = None;
        }
        if self.cable.is_some() && cable.is_none() {
            self.cable = None;
        }
        if self.mic.as_ref().is_some_and(|o| mic.as_ref().is_none_or(|(n, _)| *n != o.name)) {
            self.mic = None;
        }

        if want_out && self.phones.is_none() {
            if let Some((name, dev)) = &out {
                match open_out(dev, PHONES, &self.sh) {
                    Ok(stream) => self.phones = Some(Opened { _stream: stream, name: name.clone() }),
                    Err(e) => errors.push(format!("{name}: {e}")),
                }
            }
        }
        if want_cable && self.cable.is_none() {
            if let Some((name, dev)) = &cable {
                match open_out(dev, CABLE, &self.sh) {
                    Ok(stream) => self.cable = Some(Opened { _stream: stream, name: name.clone() }),
                    Err(e) => errors.push(format!("{name}: {e}")),
                }
            }
        }
        if self.cfg.passthrough && self.cable.is_some() && self.mic.is_none() {
            if let Some((name, dev)) = &mic {
                match open_mic(dev, &self.sh) {
                    Ok(stream) => self.mic = Some(Opened { _stream: stream, name: name.clone() }),
                    Err(e) => errors.push(format!("{name}: {e}")),
                }
            }
        }
        self.retry_at = (!errors.is_empty()).then(|| now + SCAN_EVERY);
        self.error = errors.join("; ");
        if let Ok(mut st) = self.status.lock() {
            st.out = out.map(|(n, _)| n).unwrap_or_default();
            st.mic = mic.map(|(n, _)| n).unwrap_or_default();
        }
    }

    fn publish(&self) {
        let Ok(mut st) = self.status.lock() else { return };
        let new = Status {
            cable: self.cable_present,
            voice_live: self.mic.is_some(),
            error: self.error.clone(),
            out: st.out.clone(),
            mic: st.mic.clone(),
        };
        if *st != new {
            *st = new.clone();
            drop(st);
            let _ = self.app.emit("audio-status", new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> Shared {
        let s = Shared::default();
        s.gain[PHONES].store(1.0f32.to_bits(), Relaxed);
        s.gain[CABLE].store(1.0f32.to_bits(), Relaxed);
        s
    }

    #[test]
    fn cable_names() {
        assert!(is_cable_render("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(is_cable_capture("CABLE Output (VB-Audio Virtual Cable)"));
        assert!(!is_cable_render("Speakers (Realtek(R) Audio)"));
        assert!(!is_cable_capture("Microphone (USB Audio Device)"));
    }

    #[test]
    fn voice_resamples_and_finishes_per_device() {
        let sh = shared();
        // 1 секунда 24 кГц, постоянный уровень 0.5.
        let clip = Arc::new(Clip { rate: 24_000, data: vec![16384; 48_000] });
        sh.voices.lock().unwrap().push(Voice { id: 1, clip, gain: 1.0, pos: [0.0; 2], done: [false; 2] });
        let mut buf = vec![0.0f32; 2 * 48_100];
        sh.mix_voices(PHONES, 48_000.0, &mut buf);
        // На 48 кГц та же секунда — почти весь буфер.
        assert!((buf[1000] - 0.5).abs() < 0.01);
        assert!(buf[2 * 47_990] > 0.4);
        assert!(sh.voices.lock().unwrap()[0].done[PHONES]);
        assert!(!sh.voices.lock().unwrap()[0].done[CABLE]);
    }

    /// Синус `freq` Гц, амплитуда 0.5, частота `rate`, `secs` секунд — как клип.
    fn sine(rate: u32, freq: f64, secs: f64) -> Arc<Clip> {
        let n = (rate as f64 * secs) as usize;
        let data = (0..n)
            .flat_map(|i| {
                let v = ((i as f64 * freq * std::f64::consts::TAU / rate as f64).sin() * 16384.0) as i16;
                [v, v]
            })
            .collect();
        Arc::new(Clip { rate, data })
    }

    /// Уровень на выходе 48 кГц в дБ относительно исходника (середина, без краёв).
    fn level_db(clip: Arc<Clip>, freq_in: f64) -> f64 {
        let sh = shared();
        sh.voices.lock().unwrap().push(Voice { id: 1, clip, gain: 1.0, pos: [0.0; 2], done: [false; 2] });
        let mut buf = vec![0.0f32; 2 * 48_000];
        sh.mix_voices(CABLE, 48_000.0, &mut buf);
        let mid: Vec<f64> = buf[2 * 10_000..2 * 38_000].iter().step_by(2).map(|&x| x as f64).collect();
        let rms = (mid.iter().map(|x| x * x).sum::<f64>() / mid.len() as f64).sqrt();
        let _ = freq_in;
        20.0 * (rms / (0.5 / 2f64.sqrt())).log10()
    }

    #[test]
    fn same_rate_is_bit_exact() {
        let sh = shared();
        let clip = sine(48_000, 1000.0, 0.1);
        sh.voices.lock().unwrap().push(Voice { id: 1, clip: clip.clone(), gain: 1.0, pos: [0.0; 2], done: [false; 2] });
        let mut buf = vec![0.0f32; 2 * 4800];
        sh.mix_voices(CABLE, 48_000.0, &mut buf);
        assert!(buf.iter().zip(&clip.data).all(|(&o, &x)| o == x as f32 / 32768.0));
    }

    #[test]
    fn resampler_keeps_highs() {
        // 44,1 → 48 кГц: линейная интерполяция теряла тут −1,5…−5,5 дБ.
        for f in [1000.0, 10_000.0, 15_000.0, 18_000.0] {
            let db = level_db(sine(44_100, f, 1.0), f);
            assert!(db.abs() < 0.2, "{f} Гц: {db:.2} дБ");
        }
    }

    #[test]
    fn downsampling_does_not_alias() {
        // 96 → 48 кГц: тон 30 кГц нельзя отдать (он бы отразился в слышимые 18 кГц).
        let db = level_db(sine(96_000, 30_000.0, 1.0), 30_000.0);
        assert!(db < -60.0, "алиасинг {db:.1} дБ");
        assert!(level_db(sine(96_000, 15_000.0, 1.0), 15_000.0).abs() < 0.2);
    }

    #[test]
    fn limiter_is_transparent_below_full_scale_and_holds_overs() {
        let mut lim = Limiter::new(48_000.0);
        for i in 0..48_000 {
            let x = (i as f32 * 0.05).sin() * 0.999;
            assert_eq!(lim.process(x, -x), (x, -x));
        }
        // +6 дБ перегруза: ни одного отсчёта за пределами ±1, и это не жёсткая обрезка
        // (она срезала бы 2/3 каждой волны; лимитер касается 1.0 лишь на гребнях).
        let mut clipped = 0;
        for i in 0..48_000 {
            let x = (i as f32 * 0.05).sin() * 2.0;
            let (l, _) = lim.process(x, x);
            assert!(l.abs() <= 1.0);
            clipped += (l.abs() >= 0.9999) as u32;
        }
        assert!(clipped < 48_000 / 10, "сплошная обрезка: {clipped}");
    }

    #[test]
    fn mic_goes_into_cable_without_piling_up() {
        let sh = shared();
        sh.mic_on.store(true, Relaxed);
        sh.mic.lock().unwrap().rate = 44_100;
        let mut buf = vec![0.0f32; 2 * 480];
        // 10 секунд кусками по 10 мс: микрофон 44.1 кГц, кабель 48 кГц.
        for _ in 0..1000 {
            sh.push_mic(std::iter::repeat_n(0.25, 441));
            buf.iter_mut().for_each(|x| *x = 0.0);
            sh.mix_mic(48_000.0, &mut buf);
        }
        assert!((buf[100] - 0.25).abs() < 1e-4);
        assert!(sh.mic.lock().unwrap().q.len() < 44_100 / 10, "задержка не копится");
    }

    /// Живая проверка на настоящих устройствах: cargo test live_devices -- --ignored --nocapture
    /// Тихий тон 0,4 с уходит в наушники и в CABLE Input (если кабеля нет — во второе устройство вывода),
    /// голос с микрофона подмешивается в кабель.
    #[test]
    #[ignore]
    fn live_devices() {
        let host = cpal::default_host();
        for (n, _) in outputs(&host) {
            println!("вывод: {n}{}", if is_cable_render(&n) { "  <- CABLE" } else { "" });
        }
        for (n, _) in inputs(&host) {
            println!("ввод:  {n}");
        }
        let sh = Arc::new(shared());
        sh.gain[PHONES].store(0.05f32.to_bits(), Relaxed);
        sh.gain[CABLE].store(0.05f32.to_bits(), Relaxed);
        let (pn, pd) = pick_out(&host, "").expect("нет наушников");
        let (cn, cd) = find_cable(&host).or_else(|| outputs(&host).into_iter().find(|(n, _)| *n != pn)).unwrap_or((pn.clone(), pd.clone()));
        let (mn, md) = pick_mic(&host, "").expect("нет микрофона");
        println!("наушники: {pn}
кабель:   {cn}
микрофон: {mn}");
        let rate = 48_000;
        let data: Vec<i16> = (0..rate * 2 / 5).flat_map(|i| {
            let v = ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 20000.0) as i16;
            [v, v]
        }).collect();
        sh.voices.lock().unwrap().push(Voice { id: 1, clip: Arc::new(Clip { rate: rate as u32, data }), gain: 1.0, pos: [0.0; 2], done: [false; 2] });
        let _p = open_out(&pd, PHONES, &sh).expect("наушники не открылись");
        let _c = open_out(&cd, CABLE, &sh).expect("кабель не открылся");
        let _m = open_mic(&md, &sh).expect("микрофон не открылся");
        sh.mic_on.store(true, Relaxed);
        let t = Instant::now();
        while !sh.voices.lock().unwrap()[0].done.iter().all(|&d| d) && t.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let el = t.elapsed();
        let v = &sh.voices.lock().unwrap()[0];
        println!("доиграл за {el:?}: наушники {}, кабель {}", v.done[PHONES], v.done[CABLE]);
        assert!(v.done[PHONES] && v.done[CABLE], "звук не доиграл на обоих устройствах");
        assert!(el >= Duration::from_millis(300), "доиграл слишком быстро — устройство не забирало звук в реальном времени");
        let m = sh.mic.lock().unwrap();
        println!("микрофон: {} Гц, в буфере {} сэмплов, primed={}", m.rate, m.q.len(), m.primed);
        assert!(m.rate > 0 && m.q.len() < m.rate as usize / 5, "голос копится, а не уходит в кабель");
        assert!(!sh.broken.load(Relaxed));
    }
}

