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
//!
//! Файлы читаются в отдельных потоках: звуковой поток только раздаёт команды, поэтому длинный
//! файл не задерживает ни начало звука, ни остановку. Начала звуков с клавишами читаются заранее.

use crate::decode::{self, Clip, Trim};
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
/// Сколько памяти держать под прочитанные звуки. Звук, который играет, лежит в памяти сверх этого.
const CACHE_BYTES: usize = 32 * 1024 * 1024;
/// Из них — под заранее прочитанные звуки с горячими клавишами.
const PRELOAD_BYTES: usize = 24 * 1024 * 1024;
/// Звук больше этого целиком в памяти не держим — только начало.
const CLIP_BYTES: usize = 8 * 1024 * 1024;
/// Начало длинного звука: пока оно играет, остальное успевает прочитаться.
const HEAD_SECS: usize = 6;
/// Затухание при остановке.
const FADE_SECS: f64 = 0.04;
/// Если устройство перестало забирать звук, затухание не закончится само.
const FADE_LIMIT: Duration = Duration::from_millis(300);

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
    /// Какое чтение файла дополняет этот звук (см. `Job`).
    token: u64,
    clip: Arc<Clip>,
    /// Громкость самого звука (из его настройки в дБ).
    gain: f32,
    /// Позиция в кадрах исходника — своя у наушников и у кабеля: у них может быть разная частота.
    pos: [f64; 2],
    done: [bool; 2],
    /// По кругу; `looped` — устройство уже прошло хотя бы один круг.
    repeat: bool,
    looped: [bool; 2],
    /// Звук остановлен и затухает: `fade` идёт от 1 к 0.
    stopped: Option<Instant>,
    fade: [f32; 2],
}

impl Voice {
    fn new(id: u64, token: u64, clip: Arc<Clip>, gain: f32) -> Self {
        Self { id, token, clip, gain, pos: [0.0; 2], done: [false; 2], repeat: false, looped: [false; 2], stopped: None, fade: [1.0; 2] }
    }

    fn stop(&mut self) {
        self.stopped.get_or_insert_with(Instant::now);
    }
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
    /// Громкость голоса и его пик с прошлого опроса (для индикатора), тоже биты f32.
    voice_gain: AtomicU32,
    level: AtomicU32,
    mic: Mutex<MicBuf>,
    mic_on: AtomicBool,
    broken: AtomicBool,
}

impl Shared {
    fn set_gains(&self, s: &Settings) {
        self.gain[PHONES].store(db_gain(s.self_db).to_bits(), Relaxed);
        self.gain[CABLE].store(db_gain(s.mic_db).to_bits(), Relaxed);
        self.voice_gain.store(db_gain(s.voice_db).to_bits(), Relaxed);
    }

    fn stop_where(&self, f: impl Fn(&Voice) -> bool) {
        if let Ok(mut vs) = self.voices.lock() {
            vs.iter_mut().filter(|v| f(v)).for_each(Voice::stop);
        }
    }

    /// Подмешивает звуки в стерео-буфер `out` (L, R, L, R…) для устройства с частотой `rate`.
    fn mix_voices(&self, t: usize, rate: f64, out: &mut [f32]) {
        let dev = f32::from_bits(self.gain[t].load(Relaxed));
        let Ok(mut vs) = self.voices.lock() else { return };
        let fade_step = (1.0 / (FADE_SECS * rate)) as f32;
        for v in vs.iter_mut().filter(|v| !v.done[t]) {
            let g = dev * v.gain / 32768.0;
            let clip = v.clip.clone();
            let n = clip.frames();
            let step = clip.rate as f64 / rate;
            // Частоты совпали — без пересчёта, отсчёт в отсчёт.
            let k = (step != 1.0).then(|| kernel(rate, clip.rate as f64));
            // Сколько кадров вперёд нужно ресемплеру: до края непрочитанного не доходим.
            let ahead = if k.is_some() { HALF as usize } else { 0 };
            let mut pos = v.pos[t];
            for o in out.chunks_exact_mut(2) {
                let mut amp = g;
                if v.stopped.is_some() {
                    v.fade[t] -= fade_step;
                    if v.fade[t] <= 0.0 {
                        v.done[t] = true;
                        break;
                    }
                    amp *= v.fade[t];
                }
                if !clip.complete && pos as usize + ahead >= n {
                    // Остальное ещё читается — ждём.
                    continue;
                }
                if pos >= n as f64 {
                    if !v.repeat {
                        v.done[t] = true;
                        break;
                    }
                    pos %= n as f64;
                    v.looped[t] = true;
                }
                let i = pos as usize;
                let Some(k) = k else {
                    let (l, r) = clip.frame(i);
                    o[0] += l * amp;
                    o[1] += r * amp;
                    pos += 1.0;
                    continue;
                };
                let fp = (pos - i as f64) * PHASES as f64;
                let p = (fp as usize).min(PHASES - 1);
                let a = (fp - p as f64) as f32;
                let (r0, r1) = (k.row(p), k.row(p + 1));
                let coef: [f32; TAPS] = std::array::from_fn(|j| r0[j] + (r1[j] - r0[j]) * a);
                let base = i as i64 - (HALF - 1);
                let (mut l, mut r) = (0f32, 0f32);
                let whole = if base >= 0 { clip.window(base as usize, TAPS) } else { None };
                if let Some(w) = whole {
                    // Обычный случай — окно целиком внутри куска, без проверок.
                    for (c, f) in coef.iter().zip(w.chunks_exact(2)) {
                        l += f[0] as f32 * c;
                        r += f[1] as f32 * c;
                    }
                } else {
                    for (j, c) in coef.iter().enumerate() {
                        let mut idx = base + j as i64;
                        // На стыке кругов соседние отсчёты берём с другого конца.
                        if v.repeat && clip.complete && (idx >= n as i64 || v.looped[t]) {
                            idx = idx.rem_euclid(n as i64);
                        }
                        if (0..n as i64).contains(&idx) {
                            let f = clip.frame(idx as usize);
                            l += f.0 * c;
                            r += f.1 * c;
                        }
                    }
                }
                o[0] += l * amp;
                o[1] += r * amp;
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
        let g = f32::from_bits(self.voice_gain.load(Relaxed));
        let mut pos = m.pos;
        for o in out.chunks_exact_mut(2) {
            let i = pos as usize;
            if i + 1 >= m.q.len() {
                m.primed = false;
                break;
            }
            let k = (pos - i as f64) as f32;
            let s = (m.q[i] + (m.q[i + 1] - m.q[i]) * k) * g;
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
        let mut peak = 0f32;
        m.q.extend(samples.inspect(|x| peak = peak.max(x.abs())));
        peak *= f32::from_bits(self.voice_gain.load(Relaxed));
        self.level.store(f32::from_bits(self.level.load(Relaxed)).max(peak).to_bits(), Relaxed);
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

/// Что и как играть.
#[derive(Clone)]
pub struct Play {
    pub id: u64,
    pub path: PathBuf,
    pub trim: Trim,
    pub gain_db: f32,
    pub repeat: bool,
    /// Если звук уже играет — остановить, а не начать заново.
    pub toggle: bool,
    /// Послушать обрезку: только в наушники.
    pub preview: bool,
}

/// Звук для чтения заранее.
pub type Want = (u64, PathBuf, Trim);

enum Cmd {
    Play(Play),
    Stop(Option<u64>),
    Config(Cfg),
    Forget(u64),
    Rescan,
    Preload(Vec<Want>),
    /// Прочитано начало звука или весь звук — ответ на чтение с этим номером.
    Part(u64, Result<Arc<Clip>, String>),
    Preloaded(u64, Trim, Arc<Clip>),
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
        let (sh, st, cfg, back) = (shared.clone(), status.clone(), cfg_of(s), tx.clone());
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || Engine::new(Box::new(move |name, v| drop(app.emit(name, v))), sh, st, cfg, back).run(rx))
            .expect("audio thread");
        Self { shared, tx, status }
    }

    pub fn play(&self, p: Play) {
        let _ = self.tx.send(Cmd::Play(p));
    }

    /// Громкость звука поменяли, пока он играет, — слышно сразу.
    pub fn set_gain(&self, id: u64, gain_db: f32) {
        if let Ok(mut vs) = self.shared.voices.lock() {
            vs.iter_mut().filter(|v| v.id == id).for_each(|v| v.gain = db_gain(gain_db));
        }
    }

    /// Затухание начинается сразу, а команда нужна тем звукам, что ещё читаются с диска.
    pub fn stop(&self, id: u64) {
        self.shared.stop_where(|v| v.id == id);
        let _ = self.tx.send(Cmd::Stop(Some(id)));
    }

    pub fn stop_all(&self) {
        self.shared.stop_where(|_| true);
        let _ = self.tx.send(Cmd::Stop(None));
    }

    /// Какие звуки держать наготове.
    pub fn preload(&self, want: Vec<Want>) {
        let _ = self.tx.send(Cmd::Preload(want));
    }

    /// Пик голоса с прошлого вызова (1.0 — максимум) или None, если микрофон не идёт в кабель.
    pub fn mic_level(&self) -> Option<f32> {
        let peak = f32::from_bits(self.shared.level.swap(0, Relaxed));
        self.shared.mic_on.load(Relaxed).then_some(peak)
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
        self.shared.voices.lock().map(|v| sounding(&v)).unwrap_or_default()
    }
}

/// Какие звуки сейчас играют, без повторов; затухающие не в счёт.
fn sounding(vs: &[Voice]) -> Vec<u64> {
    let mut ids = Vec::new();
    for v in vs.iter().filter(|v| v.stopped.is_none()) {
        if !ids.contains(&v.id) {
            ids.push(v.id);
        }
    }
    ids
}

struct Cached {
    trim: Trim,
    clip: Arc<Clip>,
    /// У звука есть горячая клавиша — его начало должно быть в памяти всегда.
    pinned: bool,
}

/// Прочитанные звуки: короткие целиком, у длинных только начало. Нажатие играет мгновенно.
#[derive(Default)]
struct Cache {
    map: HashMap<u64, Cached>,
    /// От давно игравших к недавним.
    order: VecDeque<u64>,
    want: Vec<(u64, Trim)>,
}

impl Cache {
    fn get(&mut self, id: u64, trim: Trim) -> Option<Arc<Clip>> {
        let clip = self.map.get(&id).filter(|c| c.trim == trim)?.clip.clone();
        self.order.retain(|&x| x != id);
        self.order.push_back(id);
        Some(clip)
    }

    fn put(&mut self, id: u64, trim: Trim, clip: &Arc<Clip>) {
        let clip = if clip.complete && clip.bytes() <= CLIP_BYTES { clip.clone() } else { Arc::new(clip.head(HEAD_SECS)) };
        self.forget(id);
        self.map.insert(id, Cached { trim, clip, pinned: self.want.contains(&(id, trim)) });
        self.order.push_back(id);
        while self.bytes() > CACHE_BYTES {
            self.shrink();
        }
    }

    fn bytes(&self) -> usize {
        self.map.values().map(|c| c.clip.bytes()).sum()
    }

    /// Освобождает место: сначала давние звуки без клавиш, потом у звуков с клавишами — всё, кроме начала.
    fn shrink(&mut self) {
        if let Some(&id) = self.order.iter().find(|id| !self.map[id].pinned) {
            return self.forget(id);
        }
        for id in &self.order {
            let Some(c) = self.map.get_mut(id) else { continue };
            let head = c.clip.head(HEAD_SECS);
            if head.bytes() < c.clip.bytes() {
                c.clip = Arc::new(head);
                return;
            }
        }
        if let Some(&id) = self.order.front() {
            self.forget(id);
        }
    }

    /// Запоминает, что держать наготове, и возвращает номера тех, кого ещё нет в памяти.
    fn set_want(&mut self, want: Vec<(u64, Trim)>) -> Vec<u64> {
        self.want = want;
        for (id, c) in &mut self.map {
            c.pinned = self.want.contains(&(*id, c.trim));
        }
        self.want.iter().filter(|(id, _)| !self.map.get(id).is_some_and(|c| c.pinned)).map(|w| w.0).collect()
    }

    fn forget(&mut self, id: u64) {
        self.map.remove(&id);
        self.order.retain(|&x| x != id);
    }
}

/// Чтение звука, который уже попросили сыграть.
struct Job {
    play: Play,
    cancel: Arc<AtomicBool>,
    /// Звук уже звучит (с начала из памяти или с первого прочитанного куска).
    started: bool,
}

/// Поток живёт, пока живёт эта структура.
struct Opened<S> {
    _stream: S,
    name: String,
}

/// Событие для окна: имя и содержимое.
type Emit = Box<dyn Fn(&str, serde_json::Value) + Send>;

struct Engine {
    emit: Emit,
    sh: Arc<Shared>,
    status: Arc<Mutex<Status>>,
    cfg: Cfg,
    cache: Cache,
    tx: Sender<Cmd>,
    jobs: HashMap<u64, Job>,
    last_token: u64,
    preload_cancel: Arc<AtomicBool>,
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
    fn new(emit: Emit, sh: Arc<Shared>, status: Arc<Mutex<Status>>, cfg: Cfg, tx: Sender<Cmd>) -> Self {
        Self {
            emit,
            sh,
            status,
            cfg,
            cache: Cache::default(),
            tx,
            jobs: HashMap::new(),
            last_token: 0,
            preload_cancel: Arc::default(),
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
            let busy = !self.playing.is_empty() || !self.jobs.is_empty() || self.sh.voices.lock().map(|v| !v.is_empty()).unwrap_or(false);
            match rx.recv_timeout(Duration::from_millis(if busy { 100 } else { 1000 })) {
                Ok(cmd) => self.handle(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.tick();
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Play(p) => self.play(p),
            Cmd::Stop(id) => self.cancel(|x| id.is_none_or(|id| id == x)),
            Cmd::Preload(want) => self.preload(want),
            Cmd::Preloaded(id, trim, clip) => {
                // Пока звук читался, его могли сыграть (тогда он уже в памяти), обрезать или убрать клавишу.
                if self.cache.want.contains(&(id, trim)) && self.cache.get(id, trim).is_none() {
                    self.cache.put(id, trim, &clip);
                }
            }
            Cmd::Part(token, clip) => self.part(token, clip),
            Cmd::Config(c) => {
                if c != self.cfg {
                    self.cfg = c;
                    self.close_all();
                }
            }
            Cmd::Forget(id) => self.cache.forget(id),
            Cmd::Rescan => self.close_all(),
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

    /// Затухание звуков и отмена их чтения.
    fn cancel(&mut self, which: impl Fn(u64) -> bool) {
        self.sh.stop_where(|v| which(v.id));
        self.jobs.retain(|_, j| {
            let stop = which(j.play.id);
            j.cancel.fetch_or(stop, Relaxed);
            !stop
        });
    }

    fn play(&mut self, p: Play) {
        let active = self.jobs.values().any(|j| j.play.id == p.id) || self.sh.voices.lock().is_ok_and(|v| sounding(&v).contains(&p.id));
        // Повторное нажатие — звук начинается заново (или останавливается, если он по кругу).
        self.cancel(|id| id == p.id);
        if active && p.toggle {
            return;
        }
        self.last_token += 1;
        let token = self.last_token;
        self.last_active = Some(Instant::now());
        self.retry_at = None;
        let ready = self.cache.get(p.id, p.trim);
        if let Some(clip) = &ready {
            self.start(&p, token, clip.clone());
        }
        if ready.as_ref().is_some_and(|c| c.complete) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let (path, trim, stop, tx) = (p.path.clone(), p.trim, cancel.clone(), self.tx.clone());
        self.jobs.insert(token, Job { play: p, cancel, started: ready.is_some() });
        std::thread::spawn(move || {
            let r = decode::decode(&path, trim, None, |c| !stop.load(Relaxed) && tx.send(Cmd::Part(token, Ok(Arc::new(c.clone())))).is_ok());
            if !stop.load(Relaxed) {
                let _ = tx.send(Cmd::Part(token, r.map(Arc::new)));
            }
        });
    }

    fn start(&self, p: &Play, token: u64, clip: Arc<Clip>) {
        let mut v = Voice::new(p.id, token, clip, db_gain(p.gain_db));
        v.repeat = p.repeat;
        v.done[CABLE] = p.preview;
        if let Ok(mut vs) = self.sh.voices.lock() {
            vs.push(v);
        }
    }

    fn part(&mut self, token: u64, clip: Result<Arc<Clip>, String>) {
        let Some(job) = self.jobs.get_mut(&token) else { return };
        let play = job.play.clone();
        let started = std::mem::replace(&mut job.started, true);
        match clip {
            Ok(clip) => {
                if !started {
                    self.start(&play, token, clip.clone());
                } else if let Ok(mut vs) = self.sh.voices.lock() {
                    // Звук из памяти может быть длиннее того, что прочитано к этому моменту.
                    vs.iter_mut().filter(|v| v.token == token && (clip.complete || clip.frames() > v.clip.frames())).for_each(|v| v.clip = clip.clone());
                }
                if clip.complete {
                    self.jobs.remove(&token);
                    if !play.preview {
                        self.cache.put(play.id, play.trim, &clip);
                    }
                }
            }
            Err(e) => {
                self.jobs.remove(&token);
                self.sh.stop_where(|v| v.token == token);
                (self.emit)("play-error", serde_json::json!([play.id, e]));
            }
        }
    }

    /// Читает начала звуков с горячими клавишами, пока хватает отведённой памяти.
    fn preload(&mut self, want: Vec<Want>) {
        self.preload_cancel.store(true, Relaxed);
        let missing = self.cache.set_want(want.iter().map(|w| (w.0, w.2)).collect());
        let mut used: usize = self.cache.map.values().filter(|c| c.pinned).map(|c| c.clip.bytes()).sum();
        let queue: Vec<Want> = want.into_iter().filter(|w| missing.contains(&w.0)).collect();
        if queue.is_empty() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.preload_cancel = stop.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for (id, path, trim) in queue {
                if used >= PRELOAD_BYTES || stop.load(Relaxed) {
                    return;
                }
                if let Ok(clip) = decode::decode(&path, trim, Some(HEAD_SECS), |_| !stop.load(Relaxed)) {
                    // Чтение отменили на середине — начало неполное, не берём.
                    if stop.load(Relaxed) {
                        return;
                    }
                    used += clip.bytes();
                    let _ = tx.send(Cmd::Preloaded(id, trim, Arc::new(clip)));
                }
            }
        });
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.sh.broken.swap(false, Relaxed) {
            // Устройство выдернули или Windows его перезапустила — откроем заново.
            self.close_all();
        }
        let has_voices = self.sh.voices.lock().map(|v| !v.is_empty()).unwrap_or(false);
        if has_voices || !self.jobs.is_empty() {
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
        let (ids, alive): (Vec<u64>, Vec<u64>) = match self.sh.voices.lock() {
            Ok(mut vs) => {
                for v in vs.iter_mut() {
                    v.done[PHONES] |= p;
                    v.done[CABLE] |= c;
                }
                vs.retain(|v| !(v.done[PHONES] && v.done[CABLE]) && v.stopped.is_none_or(|t| now - t < FADE_LIMIT));
                (sounding(&vs), vs.iter().map(|v| v.token).collect())
            }
            Err(_) => Default::default(),
        };
        // Звука больше нет, а файл ещё читается — незачем.
        self.jobs.retain(|token, j| {
            let keep = !j.started || alive.contains(token);
            j.cancel.fetch_or(!keep, Relaxed);
            keep
        });
        if ids != self.playing {
            self.playing = ids;
            (self.emit)("playing", serde_json::json!(self.playing));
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
            (self.emit)("audio-status", serde_json::json!(new));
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
        s.voice_gain.store(1.0f32.to_bits(), Relaxed);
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
        let clip = Arc::new(Clip::from_samples(24_000, &vec![16384; 48_000]));
        sh.voices.lock().unwrap().push(Voice::new(1, 1, clip, 1.0));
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
        let data: Vec<i16> = (0..n)
            .flat_map(|i| {
                let v = ((i as f64 * freq * std::f64::consts::TAU / rate as f64).sin() * 16384.0) as i16;
                [v, v]
            })
            .collect();
        Arc::new(Clip::from_samples(rate, &data))
    }

    /// Уровень на выходе 48 кГц в дБ относительно исходника (середина, без краёв).
    fn level_db(clip: Arc<Clip>, freq_in: f64) -> f64 {
        let sh = shared();
        sh.voices.lock().unwrap().push(Voice::new(1, 1, clip, 1.0));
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
        sh.voices.lock().unwrap().push(Voice::new(1, 1, clip.clone(), 1.0));
        let mut buf = vec![0.0f32; 2 * 4800];
        sh.mix_voices(CABLE, 48_000.0, &mut buf);
        assert!((0..4800).all(|i| (buf[2 * i] * 32768.0, buf[2 * i + 1] * 32768.0) == clip.frame(i)));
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

    fn flat(rate: u32, frames: usize) -> Arc<Clip> {
        Arc::new(Clip::from_samples(rate, &vec![16384; frames * 2]))
    }

    fn mix(sh: &Shared, t: usize, frames: usize) -> Vec<f32> {
        let mut buf = vec![0.0f32; frames * 2];
        sh.mix_voices(t, 48_000.0, &mut buf);
        buf.iter().step_by(2).copied().collect()
    }

    #[test]
    fn stop_fades_out_instead_of_cutting() {
        for rate in [48_000, 44_100] {
            let sh = shared();
            sh.voices.lock().unwrap().push(Voice::new(1, 1, flat(rate, 48_000), 1.0));
            assert!((mix(&sh, PHONES, 4800)[4799] - 0.5).abs() < 0.001);
            sh.stop_where(|v| v.id == 1);
            assert!(sounding(&sh.voices.lock().unwrap()).is_empty(), "для окна звук уже остановлен");
            // Буферами по 10 мс, как их просит устройство.
            let tail: Vec<f32> = (0..10).flat_map(|_| mix(&sh, PHONES, 480)).collect();
            assert!(tail.windows(2).all(|w| w[1] <= w[0] + 1e-4 && w[0] - w[1] < 0.001), "плавно, без скачков");
            let len = tail.iter().filter(|x| **x > 0.0).count();
            assert!((1900..=1921).contains(&len), "около 40 мс: {len}");
            // У каждого устройства затухание своё.
            let v = &sh.voices.lock().unwrap()[0];
            assert_eq!((v.done, v.fade[CABLE]), ([true, false], 1.0));
        }
    }

    #[test]
    fn repeat_goes_round_without_a_gap() {
        for rate in [48_000, 44_100] {
            let sh = shared();
            // Ровно 10 периодов — стык кругов не должен быть слышен.
            let clip = sine(rate, 1000.0, 0.01);
            let mut v = Voice::new(1, 1, clip, 1.0);
            v.repeat = true;
            sh.voices.lock().unwrap().push(v);
            let out = mix(&sh, CABLE, 48_000);
            assert!(!sh.voices.lock().unwrap()[0].done[CABLE]);
            let worst = (4800..48_000)
                .map(|i| (out[i] - 0.5 * (i as f32 * 1000.0 * std::f32::consts::TAU / 48_000.0).sin()).abs())
                .fold(0.0, f32::max);
            assert!(worst < 0.01, "{rate}: {worst}");
        }
    }

    #[test]
    fn unfinished_sound_waits_and_goes_on() {
        let sh = shared();
        let full = flat(48_000, decode::CHUNK * 3);
        let head = Arc::new(full.head(1));
        let n = head.frames();
        assert!(!head.complete);
        sh.voices.lock().unwrap().push(Voice::new(1, 1, head, 1.0));
        let out = mix(&sh, PHONES, n + 100);
        assert_eq!((out[n - 1], out[n]), (0.5, 0.0));
        assert!(!sh.voices.lock().unwrap()[0].done[PHONES], "не доиграл, а ждёт");
        sh.voices.lock().unwrap()[0].clip = full;
        assert_eq!(mix(&sh, PHONES, 10), [0.5; 10]);
    }

    #[test]
    fn cache_stays_within_budget_and_keeps_hotkey_sounds() {
        let mut c = Cache::default();
        let t = Trim::default();
        assert_eq!(c.set_want(vec![(1, t), (2, t)]), [1, 2]);
        let secs = |n: usize| flat(48_000, 48_000 * n);
        c.put(1, t, &secs(3));
        c.put(2, t, &secs(100));
        assert!(!c.get(2, t).unwrap().complete, "у длинного — только начало");
        assert!(c.set_want(vec![(1, t), (2, t)]).is_empty());
        for id in 10..40 {
            c.put(id, t, &secs(30));
            assert!(c.bytes() <= CACHE_BYTES);
        }
        assert!(c.get(1, t).is_some() && c.get(2, t).is_some());
        assert!(c.get(39, t).is_some() && c.get(10, t).is_none());
        // Другая обрезка — другой звук.
        assert!(c.get(1, Trim { start: 5, end: 0 }).is_none());
        // Много звуков с клавишами: место поровну, у каждого остаётся начало.
        c.set_want((10..16).map(|id| (id, t)).collect());
        (10..16).for_each(|id| c.put(id, t, &secs(40)));
        assert!(c.bytes() <= CACHE_BYTES);
        assert!((10..16).all(|id| c.get(id, t).is_some()));
    }

    /// Движок без настоящих устройств: `tick` не вызываем, команды разбираем сами.
    fn engine() -> (Engine, mpsc::Receiver<Cmd>, Arc<Mutex<Vec<String>>>) {
        let (tx, rx) = mpsc::channel();
        let log = Arc::new(Mutex::new(Vec::new()));
        let l = log.clone();
        let emit: Emit = Box::new(move |n, v| l.lock().unwrap().push(format!("{n} {v}")));
        (Engine::new(emit, Arc::new(shared()), Arc::default(), Cfg::default(), tx), rx, log)
    }

    /// Ждёт, пока прочитается всё, что начали читать.
    fn settle(e: &mut Engine, rx: &mpsc::Receiver<Cmd>) {
        while !e.jobs.is_empty() {
            e.handle(rx.recv_timeout(Duration::from_secs(20)).expect("чтение не закончилось"));
        }
    }

    fn ask(id: u64, path: &std::path::Path) -> Play {
        Play { id, path: path.into(), trim: Trim::default(), gain_db: 0.0, repeat: false, toggle: false, preview: false }
    }

    #[test]
    fn engine_starts_long_sounds_early_and_stops_unread_ones() {
        let p = crate::library::tests::temp("engine").join("long.wav");
        let frames = decode::CHUNK as u32 * 6;
        decode::tests::wav(&p, frames, |_| 1000);
        let (mut e, rx, log) = engine();
        let voices = |e: &Engine| e.sh.voices.lock().unwrap().iter().filter(|v| v.stopped.is_none()).map(|v| (v.clip.frames(), v.clip.complete)).collect::<Vec<_>>();

        // Первое нажатие: команда не читает файл сама, звук начинается с первого куска, потом дополняется.
        e.handle(Cmd::Play(ask(1, &p)));
        assert!(voices(&e).is_empty() && e.jobs.len() == 1);
        e.handle(rx.recv_timeout(Duration::from_secs(20)).unwrap());
        assert_eq!(voices(&e), [(decode::CHUNK, false)]);
        settle(&mut e, &rx);
        assert_eq!(voices(&e), [(frames as usize, true)]);
        // Второе — мгновенно из памяти, заново и в одном экземпляре.
        e.handle(Cmd::Play(ask(1, &p)));
        assert_eq!((voices(&e).len(), e.jobs.len()), (1, 0));

        // Клавишу отпустили раньше, чем файл начал читаться, — звук так и не начнётся.
        e.handle(Cmd::Play(ask(2, &p)));
        e.handle(Cmd::Stop(Some(2)));
        while let Ok(c) = rx.recv_timeout(Duration::from_millis(300)) {
            e.handle(c);
        }
        assert!(!e.sh.voices.lock().unwrap().iter().any(|v| v.id == 2));

        // Звук по кругу: второе нажатие останавливает.
        let round = Play { repeat: true, toggle: true, ..ask(1, &p) };
        e.handle(Cmd::Stop(None));
        e.handle(Cmd::Play(round.clone()));
        assert_eq!(voices(&e).len(), 1);
        e.handle(Cmd::Play(round));
        assert!(voices(&e).is_empty());

        // Прослушивание обрезки в кабель не идёт и память звука не меняет.
        e.handle(Cmd::Play(Play { trim: Trim { start: 0, end: 500 }, preview: true, ..ask(1, &p) }));
        settle(&mut e, &rx);
        assert!(e.sh.voices.lock().unwrap().iter().any(|v| v.done == [false, true]));
        assert!(e.cache.get(1, Trim::default()).is_some());

        assert!(log.lock().unwrap().is_empty());
        e.handle(Cmd::Play(ask(3, std::path::Path::new("нет такого.wav"))));
        settle(&mut e, &rx);
        assert_eq!(*log.lock().unwrap(), ["play-error [3,\"Файл не найден\"]"]);
    }

    #[test]
    fn sounds_with_hotkeys_are_read_ahead() {
        let p = crate::library::tests::temp("preload").join("a.wav");
        decode::tests::wav(&p, 8000 * 60, |_| 1000);
        let (mut e, rx, _) = engine();
        let t = Trim::default();
        e.handle(Cmd::Preload(vec![(1, p.clone(), t), (2, "нет.wav".into(), t), (3, p.clone(), t)]));
        for _ in 0..2 {
            e.handle(rx.recv_timeout(Duration::from_secs(20)).unwrap());
        }
        let head = e.cache.get(1, t).unwrap();
        assert!(!head.complete && head.frames() >= HEAD_SECS * 8000 && head.frames() < 8000 * 60);
        // Первое же нажатие играет сразу, остальное дочитывается.
        e.handle(Cmd::Play(ask(3, &p)));
        assert_eq!(e.sh.voices.lock().unwrap().len(), 1);
        settle(&mut e, &rx);
        assert!(e.sh.voices.lock().unwrap()[0].clip.complete);
        // Клавишу убрали — место можно занять другим.
        assert!(e.cache.set_want(vec![(3, t)]).is_empty());
        assert!(!e.cache.map[&1].pinned && e.cache.map[&3].pinned);
    }

    #[test]
    fn mic_volume_and_level() {
        let sh = shared();
        sh.mic_on.store(true, Relaxed);
        sh.mic.lock().unwrap().rate = 48_000;
        sh.voice_gain.store(2.0f32.to_bits(), Relaxed);
        sh.push_mic(std::iter::repeat_n(0.25, 4800));
        assert_eq!(f32::from_bits(sh.level.load(Relaxed)), 0.5);
        let mut buf = vec![0.0f32; 960];
        sh.mix_mic(48_000.0, &mut buf);
        assert_eq!(buf[100], 0.5);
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
        sh.voices.lock().unwrap().push(Voice::new(1, 1, Arc::new(Clip::from_samples(rate as u32, &data)), 1.0));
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

