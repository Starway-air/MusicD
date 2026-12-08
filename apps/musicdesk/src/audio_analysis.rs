//! Bounded streaming analysis for the lyric timing overview; runs only on explicit request.
use anyhow::{Result, bail};
use rodio::Source;
use rustfft::{FftPlanner, num_complex::Complex};
use std::{fs::File, path::Path, time::Duration};
#[derive(Debug)]
pub struct Analysis {
    pub png: Vec<u8>,
    pub duration_ms: u64,
}
pub fn analyze(path: &Path, cancel: &std::sync::atomic::AtomicBool) -> Result<Analysis> {
    let decoder = rodio::Decoder::try_from(File::open(path)?)?;
    let channels = decoder.channels() as usize;
    let sample_rate = decoder.sample_rate() as usize;
    if channels == 0 || sample_rate == 0 {
        bail!("无效音频参数");
    }
    let hop = (sample_rate / 20).max(1);
    let mut samples = decoder;
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(1024);
    let mut peaks = Vec::new();
    let mut spectra = Vec::new();
    let mut block = vec![Complex::new(0., 0.); 1024];
    let mut count = 0usize;
    let mut peak = 0f32;
    let mut buffer = std::collections::VecDeque::with_capacity(1024);
    let maximum = sample_rate.saturating_mul(60 * 60 * 2);
    loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            bail!("已取消分析");
        }
        let mut sum = 0.;
        let mut read = 0;
        for _ in 0..channels {
            if let Some(s) = samples.next() {
                sum += s;
                read += 1;
            }
        }
        if read == 0 {
            break;
        }
        let mono = sum / read as f32;
        peak = peak.max(mono.abs());
        buffer.push_back(mono);
        if buffer.len() > 1024 {
            buffer.pop_front();
        }
        count += 1;
        if count.is_multiple_of(hop) {
            peaks.push(peak);
            peak = 0.;
            for (i, v) in block.iter_mut().enumerate() {
                let x = buffer.get(i).copied().unwrap_or(0.);
                let window = 0.5 - 0.5 * (2. * std::f32::consts::PI * i as f32 / 1023.).cos();
                *v = Complex::new(x * window, 0.);
            }
            fft.process(&mut block);
            let mut bands = [0f32; 48];
            for (band, value) in bands.iter_mut().enumerate() {
                let a = (1.08f32.powi(band as i32) * 2.).floor() as usize;
                let b = (1.08f32.powi(band as i32 + 1) * 2.).ceil() as usize;
                *value = block[a.min(511)..b.clamp(a.min(511) + 1, 512)]
                    .iter()
                    .map(|c| c.norm())
                    .fold(0., f32::max);
            }
            spectra.push(bands);
        }
        if count >= maximum {
            bail!("波形分析暂支持两小时以内的音频");
        }
    }
    if peaks.is_empty() {
        bail!("没有可分析的音频样本");
    }
    let width = 1200u32;
    let height = 160u32;
    let mut img = image::RgbImage::from_pixel(width, height, image::Rgb([28, 30, 34]));
    for x in 0..width {
        let from = x as usize * peaks.len() / width as usize;
        let to = ((x as usize + 1) * peaks.len() / width as usize)
            .max(from + 1)
            .min(peaks.len());
        let p = peaks[from.min(peaks.len() - 1)..to]
            .iter()
            .copied()
            .fold(0f32, f32::max)
            .min(1.);
        let h = (p * 24.) as i32;
        for y in (28 - h).max(0)..(28 + h).min(56) {
            img.put_pixel(x, y as u32, image::Rgb([150, 171, 188]));
        }
        let frame = &spectra[from.min(spectra.len() - 1)];
        for y in 62..height {
            let bin = ((height - 1 - y) * 48 / (height - 62)).min(47) as usize;
            let level = ((frame[bin].max(0.0001).log10() + 2.) / 4.).clamp(0., 1.);
            img.put_pixel(
                x,
                y,
                image::Rgb([
                    (35. + 180. * level) as u8,
                    (35. + 110. * level) as u8,
                    (48. + 140. * level) as u8,
                ]),
            );
        }
    }
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut png, image::ImageFormat::Png)?;
    Ok(Analysis {
        png: png.into_inner(),
        duration_ms: count as u64 * 1000 / sample_rate as u64,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LosslessVerdict {
    Genuine,
    SuspectTranscode,
    LossyFormat,
    Unknown,
}

#[derive(Clone, Debug)]
pub struct LosslessCheckReport {
    #[allow(dead_code)]
    pub cutoff_hz: u32,
    #[allow(dead_code)]
    pub sample_rate: u32,
    pub verdict: LosslessVerdict,
    pub summary: String,
}

/// Estimates whether a lossless audio file has a high-frequency cutoff typical
/// of an earlier lossy encode. Decoding is bounded to a 20 second seek and a
/// five second analysis window.
pub fn detect_lossless_authenticity(path: &Path) -> Result<LosslessCheckReport> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(
        extension.as_str(),
        "mp3" | "m4a" | "aac" | "ogg" | "opus" | "wma"
    ) {
        return Ok(LosslessCheckReport {
            cutoff_hz: 0,
            sample_rate: 0,
            verdict: LosslessVerdict::LossyFormat,
            summary: "该文件使用有损音频格式，无需进行频谱检测".to_owned(),
        });
    }

    if !matches!(extension.as_str(), "flac" | "wav" | "aiff" | "alac" | "ape") {
        return Ok(LosslessCheckReport {
            cutoff_hz: 0,
            sample_rate: 0,
            verdict: LosslessVerdict::Unknown,
            summary: "无法识别该音频格式的频谱特征".to_owned(),
        });
    }

    let decoder = rodio::Decoder::try_from(File::open(path)?)?;
    let channels = decoder.channels() as usize;
    let sample_rate = decoder.sample_rate();
    if sample_rate < 40_000 || channels == 0 {
        return Ok(unknown_lossless_report(sample_rate, 0));
    }

    let mut samples = decoder.skip_duration(Duration::from_secs(20));
    let maximum_frames = (sample_rate as usize).saturating_mul(5).min(2_000_000);
    let mut mono = Vec::with_capacity(maximum_frames);
    for _ in 0..maximum_frames {
        let mut sum = 0.0f32;
        let mut read = 0usize;
        for _ in 0..channels {
            if let Some(sample) = samples.next() {
                sum += sample;
                read += 1;
            } else {
                break;
            }
        }
        if read == 0 {
            break;
        }
        mono.push(sum / read as f32);
    }

    if mono.len() < 2048 {
        return Ok(unknown_lossless_report(sample_rate, 0));
    }

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(2048);
    let mut spectrum = vec![0.0f64; 1025];
    let mut frames = 0u64;
    let mut block = vec![Complex::new(0.0f32, 0.0f32); 2048];
    for start in (0..=mono.len() - 2048).step_by(1024) {
        for (index, value) in block.iter_mut().enumerate() {
            let window = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * index as f32 / 2047.0).cos();
            *value = Complex::new(mono[start + index] * window, 0.0);
        }
        fft.process(&mut block);
        for (power, value) in spectrum.iter_mut().zip(&block[..1025]) {
            *power += f64::from(value.norm_sqr());
        }
        frames += 1;
    }

    let peak_power = spectrum.iter().copied().fold(0.0f64, f64::max);
    if frames == 0 || peak_power <= f64::EPSILON {
        return Ok(unknown_lossless_report(sample_rate, 0));
    }
    let threshold = peak_power * 1.0e-6;
    let last_active_bin = spectrum
        .iter()
        .rposition(|power| *power >= threshold)
        .unwrap_or_default();
    let cutoff_hz = ((last_active_bin as u64 * u64::from(sample_rate)) / 2048) as u32;
    let cutoff_khz = cutoff_hz as f32 / 1000.0;
    let (verdict, summary) = if cutoff_hz < 16_500 {
        (
            LosslessVerdict::SuspectTranscode,
            format!("截止频率约 {cutoff_khz:.1} kHz，疑似由有损音频转码"),
        )
    } else if cutoff_hz >= 18_500 {
        (
            LosslessVerdict::Genuine,
            format!("频谱延伸至 {cutoff_khz:.1} kHz，符合真无损特征"),
        )
    } else {
        (
            LosslessVerdict::Unknown,
            format!("截止频率约 {cutoff_khz:.1} kHz，频谱偏柔和或为低频人声/轻音乐"),
        )
    };
    Ok(LosslessCheckReport {
        cutoff_hz,
        sample_rate,
        verdict,
        summary,
    })
}

fn unknown_lossless_report(sample_rate: u32, cutoff_hz: u32) -> LosslessCheckReport {
    LosslessCheckReport {
        cutoff_hz,
        sample_rate,
        verdict: LosslessVerdict::Unknown,
        summary: "音频采样率过低或有效样本不足，无法判断频谱特征".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    #[test]
    fn analysis_decodes_audio_and_respects_cancellation() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.mp3");
        let a = analyze(&path, &AtomicBool::new(false)).unwrap();
        assert!(a.duration_ms > 0 && a.duration_ms < 5000);
        let image = image::load_from_memory(&a.png).unwrap();
        assert_eq!((image.width(), image.height()), (1200, 160));
        assert!(
            analyze(&path, &AtomicBool::new(true))
                .unwrap_err()
                .to_string()
                .contains("取消")
        );
    }
}
