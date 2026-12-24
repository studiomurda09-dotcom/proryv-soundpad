//! Чтение mp3 / wav / ogg в память: стерео, 16 бит — вдвое меньше памяти, чем float.
//!
//! Звук хранится кусками, и играть его можно, пока остальное ещё читается:
//! длинный файл начинает звучать сразу, а не после полной расшифровки.

use std::{fs::File, path::Path, sync::Arc};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{DecoderOptions, CODEC_TYPE_NULL},
    errors::Error,
    formats::{FormatOptions, FormatReader, Track},
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
};

/// Длиннее 10 минут не играем: это уже не звук для саундпада, а память не резиновая.
const MAX_SECONDS: u64 = 600;
const TOO_LONG: &str = "Звук длиннее 10 минут";
/// Кадров (пар L, R) в одном куске: ~0,7 с, 128 КБ.
pub const CHUNK: usize = 1 << 15;
/// Обрезка почти всегда попадает в середину волны — сглаживаем край, чтобы не щёлкало.
const EDGE_MS: u64 = 5;

/// Какую часть файла играть, мс. `end` = 0 — до конца.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Trim {
    pub start: u64,
    pub end: u64,
}

#[derive(Clone)]
pub struct Clip {
    pub rate: u32,
    /// Куски по CHUNK кадров (последний короче), внутри чередуются L, R.
    chunks: Vec<Arc<Vec<i16>>>,
    frames: usize,
    /// false — это начало звука, остальное ещё читается.
    pub complete: bool,
}

impl Clip {
    fn new(rate: u32) -> Self {
        Self { rate, chunks: Vec::new(), frames: 0, complete: false }
    }

    fn push(&mut self, chunk: Vec<i16>) {
        self.frames += chunk.len() / 2;
        self.chunks.push(Arc::new(chunk));
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn bytes(&self) -> usize {
        self.frames * 4
    }

    pub fn frame(&self, i: usize) -> (f32, f32) {
        let (c, k) = (&self.chunks[i / CHUNK], i % CHUNK * 2);
        (c[k] as f32, c[k + 1] as f32)
    }

    /// Окно из `n` кадров, если оно целиком лежит в одном куске.
    pub fn window(&self, from: usize, n: usize) -> Option<&[i16]> {
        let k = from % CHUNK;
        self.chunks.get(from / CHUNK)?.get(2 * k..2 * (k + n))
    }

    /// Первые куски — не меньше `secs` секунд. Память общая с исходным звуком.
    pub fn head(&self, secs: usize) -> Clip {
        let n = (secs * self.rate as usize).div_ceil(CHUNK);
        if n >= self.chunks.len() {
            return self.clone();
        }
        Clip { rate: self.rate, chunks: self.chunks[..n].to_vec(), frames: n * CHUNK, complete: false }
    }

    #[cfg(test)]
    pub fn from_samples(rate: u32, data: &[i16]) -> Self {
        let mut c = Self::new(rate);
        data.chunks(CHUNK * 2).for_each(|d| c.push(d.to_vec()));
        c.complete = true;
        c
    }
}

fn open(path: &Path) -> Result<Box<dyn FormatReader>, String> {
    let file = File::open(path).map_err(|_| "Файл не найден".to_string())?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map(|p| p.format)
        .map_err(|_| "Не удалось прочитать звук: формат не распознан".to_string())
}

fn track(f: &dyn FormatReader) -> Result<&Track, String> {
    f.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or_else(|| "В файле нет звука".into())
}

/// Быстрая проверка при добавлении: файл открывается и в нём есть звуковая дорожка.
pub fn probe(path: &Path) -> Result<(), String> {
    track(open(path)?.as_ref()).map(|_| ())
}

/// Отдаёт файл по кадрам: `sink(частота, L, R)`, пока тот возвращает true.
/// `known(частота, кадров)` вызывается до чтения, если длина записана в файле.
fn stream(
    path: &Path,
    known: impl FnOnce(u32, u64) -> Result<(), String>,
    mut sink: impl FnMut(u32, i16, i16) -> bool,
) -> Result<(), String> {
    let mut format = open(path)?;
    let track = track(format.as_ref())?;
    let track_id = track.id;
    if let (Some(rate), Some(n)) = (track.codec_params.sample_rate, track.codec_params.n_frames) {
        known(rate, n)?;
    }
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| "Этот кодек не поддерживается".to_string())?;
    let mut buf: Option<SampleBuffer<f32>> = None;

    while let Ok(packet) = format.next_packet() {
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // Битый кусок посреди файла — пропускаем, как делают плееры.
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *decoded.spec();
        let ch = spec.channels.count().max(1);
        let b = match &mut buf {
            Some(b) if b.capacity() >= decoded.capacity() * ch => b,
            _ => buf.insert(SampleBuffer::new(decoded.capacity() as u64, spec)),
        };
        b.copy_interleaved_ref(decoded);
        for f in b.samples().chunks_exact(ch) {
            let (l, r) = if ch == 1 { (f[0], f[0]) } else { (f[0], f[1]) };
            if !sink(spec.rate, to_i16(l), to_i16(r)) {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// Читает отрезок звука. `part` получает готовое начало, пока звук читается дальше
/// (когда прочитано 1, 2, 4, 8… кусков); вернёт false — чтение прекращается.
/// `head` ограничивает чтение первыми секундами отрезка.
pub fn decode(path: &Path, trim: Trim, head: Option<usize>, mut part: impl FnMut(&Clip) -> bool) -> Result<Clip, String> {
    let at = |ms: u64, rate: u32| ms * rate as u64 / 1000;
    let mut clip = Clip::new(0);
    let mut buf: Vec<i16> = Vec::new();
    let mut seen = 0u64;
    let (mut stopped, mut long) = (false, false);

    stream(
        path,
        |rate, n| {
            let end = if trim.end > 0 { at(trim.end, rate).min(n) } else { n };
            let len = end.saturating_sub(at(trim.start, rate));
            if len > MAX_SECONDS * rate as u64 { Err(TOO_LONG.into()) } else { Ok(()) }
        },
        |rate, l, r| {
            if clip.rate == 0 {
                clip.rate = rate;
            }
            let i = seen;
            seen += 1;
            let start = at(trim.start, rate);
            if i < start {
                return true;
            }
            if trim.end > 0 && i >= at(trim.end, rate) {
                return false;
            }
            let edge = at(EDGE_MS, rate).max(1);
            let mut g = 1.0f32;
            if start > 0 {
                g = g.min((i - start) as f32 / edge as f32);
            }
            if trim.end > 0 {
                g = g.min((at(trim.end, rate) - 1 - i) as f32 / edge as f32);
            }
            buf.push((l as f32 * g) as i16);
            buf.push((r as f32 * g) as i16);
            if buf.len() == CHUNK * 2 {
                clip.push(std::mem::replace(&mut buf, Vec::with_capacity(CHUNK * 2)));
                if clip.frames as u64 > MAX_SECONDS * rate as u64 {
                    long = true;
                    return false;
                }
                if head.is_some_and(|s| clip.frames >= s * rate as usize) || (clip.chunks.len().is_power_of_two() && !part(&clip)) {
                    stopped = true;
                    return false;
                }
            }
            true
        },
    )?;
    if long {
        return Err(TOO_LONG.into());
    }
    if !stopped {
        if !buf.is_empty() {
            buf.shrink_to_fit();
            clip.push(buf);
        }
        clip.complete = true;
    }
    if clip.frames == 0 {
        return Err("В файле нет звука".into());
    }
    Ok(clip)
}

/// Длина файла и его «волна» для окна обрезки: `n` столбиков 0..=100.
#[derive(serde::Serialize, Debug)]
pub struct Wave {
    pub ms: u64,
    pub peaks: Vec<u8>,
}

pub fn wave(path: &Path, n: usize) -> Result<Wave, String> {
    // Сначала пики по 10 мс, потом сжимаем их до `n`: длину заранее знают не все файлы.
    let mut fine: Vec<u16> = Vec::new();
    let (mut rate, mut frames) = (0u32, 0u64);
    stream(
        path,
        |_, _| Ok(()),
        |r, a, b| {
            rate = r;
            let slot = (frames * 100 / r as u64) as usize;
            if slot >= fine.len() {
                fine.push(0);
            }
            if let Some(p) = fine.last_mut() {
                *p = (*p).max(a.unsigned_abs()).max(b.unsigned_abs());
            }
            frames += 1;
            true
        },
    )?;
    if frames == 0 {
        return Err("В файле нет звука".into());
    }
    let top = fine.iter().copied().max().unwrap_or(1).max(1) as u32;
    let len = fine.len();
    let peaks = (0..n)
        .map(|i| {
            let from = i * len / n;
            let to = ((i + 1) * len / n).max(from + 1).min(len);
            (fine[from.min(len - 1)..to].iter().copied().max().unwrap_or(0) as u32 * 100 / top) as u8
        })
        .collect();
    Ok(Wave { ms: frames * 1000 / rate as u64, peaks })
}

fn to_i16(s: f32) -> i16 {
    (s.clamp(-1.0, 1.0) * 32767.0) as i16
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Настоящий wav-файл: моно, 16 бит, 8 кГц; отсчёт номер i равен `f(i)`.
    pub fn wav(path: &Path, frames: u32, f: impl Fn(u32) -> i16) {
        let rate = 8000u32;
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend((36 + frames * 2).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend([1, 0, 1, 0]);
        b.extend(rate.to_le_bytes());
        b.extend((rate * 2).to_le_bytes());
        b.extend([2, 0, 16, 0]);
        b.extend(b"data");
        b.extend((frames * 2).to_le_bytes());
        (0..frames).for_each(|i| b.extend(f(i).to_le_bytes()));
        std::fs::write(path, b).unwrap();
    }

    fn file(name: &str, frames: u32, f: impl Fn(u32) -> i16) -> PathBuf {
        let p = crate::library::tests::temp(name).join("a.wav");
        wav(&p, frames, f);
        p
    }

    fn all(c: &Clip) -> Vec<f32> {
        (0..c.frames()).map(|i| c.frame(i).0).collect()
    }

    #[test]
    fn trim_keeps_exact_part_with_soft_edges() {
        // 4 секунды, постоянный уровень.
        let p = file("trim", 32_000, |_| 10_000);
        let c = decode(&p, Trim { start: 1000, end: 2500 }, None, |_| true).unwrap();
        assert!(c.complete);
        assert_eq!(c.frames(), 8000 * 3 / 2);
        let d = all(&c);
        assert_eq!((d[0], *d.last().unwrap()), (0.0, 0.0), "края обрезки без щелчка");
        assert!(d[40..d.len() - 40].iter().all(|&x| (x - 10_000.0).abs() <= 2.0), "середина не тронута");
        // Конец дальше файла — просто до конца; начало дальше файла — звука нет.
        assert_eq!(decode(&p, Trim { start: 3000, end: 99_000 }, None, |_| true).unwrap().frames(), 8000);
        assert!(decode(&p, Trim { start: 5000, end: 0 }, None, |_| true).is_err());
        // Без обрезки ни один отсчёт не меняется.
        let whole = all(&decode(&p, Trim::default(), None, |_| true).unwrap());
        assert_eq!(whole.len(), 32_000);
        assert!(whole.iter().all(|x| *x == whole[0]));
    }

    #[test]
    fn long_sound_starts_before_it_is_fully_read() {
        let n = CHUNK as u32 * 5 + 100;
        let p = file("parts", n, |i| (i % 30_000) as i16);
        let mut sizes = Vec::new();
        let full = decode(&p, Trim::default(), None, |c| { sizes.push(c.frames()); assert!(!c.complete); true }).unwrap();
        assert_eq!(sizes, [CHUNK, CHUNK * 2, CHUNK * 4]);
        assert_eq!(full.frames(), n as usize);
        // Остановили звук — чтение прекращается.
        let c = decode(&p, Trim::default(), None, |_| false).unwrap();
        assert_eq!((c.frames(), c.complete), (CHUNK, false));
        // Начало совпадает с полным звуком — его можно подменить на ходу.
        let head = decode(&p, Trim::default(), Some(1), |_| true).unwrap();
        assert!(!head.complete);
        assert!((0..head.frames()).all(|i| head.frame(i) == full.frame(i)));
        assert_eq!(full.head(1).frames(), head.frames());
    }

    #[test]
    fn wave_shows_length_and_shape() {
        let p = file("wave", 16_000, |i| if i < 8000 { 1100 } else { 20_000 });
        let w = wave(&p, 10).unwrap();
        assert_eq!(w.ms, 2000);
        assert_eq!(w.peaks, [5, 5, 5, 5, 5, 100, 100, 100, 100, 100]);
    }
}
