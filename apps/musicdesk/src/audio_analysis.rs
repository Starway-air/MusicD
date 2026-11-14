//! Bounded streaming analysis for the lyric timing overview; runs only on explicit request.
use anyhow::{Result, bail};
use rodio::Source;
use rustfft::{FftPlanner, num_complex::Complex};
use std::{fs::File, path::Path};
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
