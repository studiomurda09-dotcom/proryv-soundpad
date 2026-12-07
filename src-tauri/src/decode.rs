//! Чтение mp3 / wav / ogg в память: стерео, 16 бит — вдвое меньше памяти, чем float.

use std::{fs::File, path::Path};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{DecoderOptions, CODEC_TYPE_NULL},
    errors::Error,
    formats::{FormatOptions, FormatReader},
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
};

/// Длиннее 10 минут не играем: это уже не звук для саундпада, а память не резиновая.
const MAX_SECONDS: usize = 600;

pub struct Clip {
    pub rate: u32,
    /// Чередование L, R.
    pub data: Vec<i16>,
}

impl Clip {
    pub fn frames(&self) -> usize {
        self.data.len() / 2
    }
    pub fn bytes(&self) -> usize {
        self.data.len() * 2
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

/// Быстрая проверка при добавлении: файл открывается и в нём есть звуковая дорожка.
pub fn probe(path: &Path) -> Result<(), String> {
    let f = open(path)?;
    f.tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("В файле нет звука")?;
    Ok(())
}

pub fn decode(path: &Path) -> Result<Clip, String> {
    let mut format = open(path)?;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("В файле нет звука")?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| "Этот кодек не поддерживается".to_string())?;
    let mut rate = track.codec_params.sample_rate.unwrap_or(0);
    let mut data: Vec<i16> = Vec::new();
    let mut buf: Option<SampleBuffer<f32>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(_)) | Err(Error::ResetRequired) => break,
            Err(_) => break,
        };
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
        rate = spec.rate;
        let ch = spec.channels.count().max(1);
        let b = match &mut buf {
            Some(b) if b.capacity() >= decoded.capacity() * ch => b,
            _ => buf.insert(SampleBuffer::new(decoded.capacity() as u64, spec)),
        };
        b.copy_interleaved_ref(decoded);
        for f in b.samples().chunks(ch) {
            let (l, r) = if ch == 1 { (f[0], f[0]) } else { (f[0], f[1]) };
            data.push(to_i16(l));
            data.push(to_i16(r));
        }
        if rate > 0 && data.len() / 2 > MAX_SECONDS * rate as usize {
            return Err("Звук длиннее 10 минут".into());
        }
    }
    if rate == 0 || data.is_empty() {
        return Err("В файле нет звука".into());
    }
    data.shrink_to_fit();
    Ok(Clip { rate, data })
}

fn to_i16(s: f32) -> i16 {
    (s.clamp(-1.0, 1.0) * 32767.0) as i16
}
