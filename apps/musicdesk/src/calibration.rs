//! Sample-clock metronome calibration; UI timers never determine beat timestamps.
use std::collections::BTreeMap;
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Judge {
    #[default]
    Down,
    Up,
    Midpoint,
}
impl Judge {
    pub fn label(self) -> &'static str {
        match self {
            Self::Down => "按下时刻",
            Self::Up => "松开时刻",
            Self::Midpoint => "按下与松开的中间",
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Measurement {
    pub delay_ms: i64,
    pub samples: usize,
    pub deviation_ms: f64,
}
pub struct Session {
    pub bpm: u32,
    pub judge: Judge,
    pub offsets: BTreeMap<i64, f64>,
    pub sink: Option<std::sync::Arc<rodio::Sink>>,
    pub loading: bool,
    pub down: Option<f64>,
    pub result: Option<Measurement>,
    pub message: String,
}
impl Default for Session {
    fn default() -> Self {
        Self {
            bpm: 120,
            judge: Judge::Down,
            offsets: BTreeMap::new(),
            sink: None,
            loading: false,
            down: None,
            result: None,
            message: "先听四拍，再跟随鼓点按空格或 G；有效跟拍至少十二次。".into(),
        }
    }
}
fn median(v: &[f64]) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    (v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2.
}
impl Session {
    pub fn duration_ms(&self) -> u64 {
        500 + 22 * 60000 / self.bpm as u64
    }
    pub fn record(&mut self, ms: f64) -> bool {
        if !ms.is_finite() {
            return false;
        }
        let period = 60000. / self.bpm as f64;
        let beat = ((ms - 500.) / period).round() as i64;
        let delta = ms - (500. + beat as f64 * period);
        if !(4..20).contains(&beat)
            || delta.abs() > 220f64.min(period * 0.45)
            || self.offsets.contains_key(&beat)
        {
            return false;
        }
        self.offsets.insert(beat, delta);
        self.result = self.measure();
        true
    }
    pub fn measure(&self) -> Option<Measurement> {
        if self.offsets.len() < 12 {
            return None;
        }
        let v = self.offsets.values().copied().collect::<Vec<_>>();
        let center = median(&v);
        let deviation = median(&v.iter().map(|x| (x - center).abs()).collect::<Vec<_>>());
        let accepted = v
            .into_iter()
            .filter(|x| (x - center).abs() <= (3. * deviation).max(20.))
            .collect::<Vec<_>>();
        if accepted.len() < 10 || deviation > 50. {
            return None;
        }
        Some(Measurement {
            delay_ms: median(&accepted).round() as i64,
            samples: accepted.len(),
            deviation_ms: deviation,
        })
    }
    pub fn active_sink(&self) -> Option<&std::sync::Arc<rodio::Sink>> {
        self.sink.as_ref()
    }
    pub fn is_running(&self) -> bool {
        self.loading || self.active_sink().is_some()
    }
    pub fn begin_async_start(&mut self) -> (Vec<f32>, u32) {
        self.stop();
        self.offsets.clear();
        self.result = None;
        self.loading = true;
        self.message = "正在初始化音频输出设备…".into();
        (metronome(self.bpm), 48000)
    }
    pub fn finish_async_start(
        &mut self,
        result: Result<crate::audition::AuditionPlayback, String>,
    ) -> Result<(), String> {
        self.loading = false;
        match result {
            Ok(playback) => {
                playback.sink.play();
                self.sink = Some(playback.sink);
                self.message = "先听四拍；随后跟拍十六次，空格或 G 均可。".into();
                Ok(())
            }
            Err(err) => {
                self.message = format!("无法启动校准音频：{err}");
                Err(err)
            }
        }
    }
    pub fn stop(&mut self) {
        self.loading = false;
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        self.down = None;
    }
    pub fn press(&mut self) {
        if self.down.is_some() {
            return;
        }
        let Some(ms) = self
            .active_sink()
            .map(|sink| sink.get_pos().as_secs_f64() * 1000.)
        else {
            return;
        };
        self.down = Some(ms);
        if self.judge == Judge::Down {
            self.record(ms);
        }
    }
    pub fn release(&mut self) {
        let Some(start) = self.down.take() else {
            return;
        };
        let Some(end) = self
            .active_sink()
            .map(|sink| sink.get_pos().as_secs_f64() * 1000.)
        else {
            return;
        };
        if self.judge != Judge::Down {
            self.record(if self.judge == Judge::Up {
                end
            } else {
                (start + end) / 2.
            });
        }
    }
}
pub fn metronome(bpm: u32) -> Vec<f32> {
    let rate = 48000;
    let mut samples = vec![0.; (500 + 22 * 60000 / bpm.clamp(60, 180)) as usize * rate / 1000];
    for beat in 0..20 {
        let from = (500 + beat * 60000 / bpm.clamp(60, 180)) as usize * rate / 1000;
        for i in 0..1440 {
            if let Some(sample) = samples.get_mut(from + i) {
                let t = i as f32 / rate as f32;
                *sample =
                    (2. * std::f32::consts::PI * if beat % 4 == 0 { 1320. } else { 880. } * t)
                        .sin()
                        * (-t * 180.).exp()
                        * 0.35;
            }
        }
    }
    samples
}
#[cfg(test)]
mod tests {
    use super::{Session, metronome};
    #[test]
    fn sample_clock_calibration_rejects_warmup_repeat_and_outliers() {
        let mut s = Session::default();
        assert!(!s.record(550.));
        for beat in 4..20 {
            assert!(s.record(
                500. + beat as f64 * 500.
                    + if beat == 11 {
                        200.
                    } else {
                        65. + (beat % 3) as f64
                    }
            ));
        }
        assert!(!s.record(500. + 4. * 500. + 66.));
        let m = s.measure().unwrap();
        assert!((65..=67).contains(&m.delay_ms));
        assert_eq!(m.samples, 15);
        let mut unstable = Session::default();
        for beat in 4..20 {
            unstable.record(500. + beat as f64 * 500. + if beat % 2 == 0 { -110. } else { 110. });
        }
        assert!(unstable.measure().is_none());
    }
    #[test]
    fn metronome_samples_have_silence_and_exact_sample_onsets() {
        let samples = metronome(120);
        assert!(samples[..24000].iter().all(|x| *x == 0.));
        for beat in 0..20 {
            let i = 24000 + beat * 24000;
            assert!(samples[i..i + 240].iter().any(|s| s.abs() > 0.1));
        }
    }
    #[test]
    fn async_start_lifecycle_tracks_loading_and_recovers_on_failure() {
        let mut session = Session::default();
        assert!(!session.is_running());
        let (samples, rate) = session.begin_async_start();
        assert_eq!(rate, 48000);
        assert!(!samples.is_empty());
        assert!(session.loading);
        assert!(session.is_running());
        assert!(
            session
                .finish_async_start(Err("device busy".into()))
                .is_err()
        );
        assert!(!session.loading);
        assert!(!session.is_running());
        assert!(session.message.contains("device busy"));
    }
}

#[cfg(test)]
mod audio_output_tests {
    #[test]
    #[ignore = "explicit hardware playback check; plays quiet metronome clicks on the default output"]
    fn default_audio_output_clock_pause_seek_and_speed() {
        use std::{thread::sleep, time::Duration};
        let samples = super::metronome(120);
        let peak = samples.iter().map(|v| v.abs()).fold(0f32, f32::max);
        assert!(peak > 0.1 && peak < 0.5);
        let p = crate::lyrics::Playback::samples(samples, 48000).expect("default audio output");
        sleep(Duration::from_millis(650));
        let first = p.sink.get_pos();
        assert!(first >= Duration::from_millis(400));
        p.sink.pause();
        sleep(Duration::from_millis(100));
        let paused = p.sink.get_pos();
        sleep(Duration::from_millis(120));
        assert!(p.sink.get_pos().abs_diff(paused) < Duration::from_millis(40));
        p.sink
            .try_seek(Duration::from_millis(2400))
            .expect("sample seek");
        p.sink.set_speed(1.25);
        p.sink.play();
        sleep(Duration::from_millis(220));
        assert!(p.sink.get_pos() >= Duration::from_millis(2500));
        println!(
            "hardware stream: 48kHz mono; metronome peak={peak:.3}; first_clock_ms={}; paused_clock_ms={}; seek_resume_ms={}",
            first.as_millis(),
            paused.as_millis(),
            p.sink.get_pos().as_millis()
        );
    }
}
