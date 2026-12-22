//! One-shot playback of a remembered phrase to the default output device.
//! The samples live in memory only; the stream retires itself after the clip.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig, SupportedStreamConfig};

use crate::wav;

/// cpal streams are not `Send`, but ours is only built, paused and dropped
/// behind the mutex below — never touched concurrently from two threads.
struct SendStream(Stream);

// SAFETY: see the comment on `SendStream`.
unsafe impl Send for SendStream {}

impl Drop for SendStream {
    fn drop(&mut self) {
        let _ = self.0.pause();
    }
}

struct Clip {
    samples: Vec<f32>,
    pos: usize,
}

#[derive(Default)]
pub struct Player {
    /// The live stream, tagged with the generation that started it. A newer
    /// play replaces the slot; the watchdog only retires its own generation.
    stream: Arc<Mutex<Option<(u64, SendStream)>>>,
    generation: u64,
}

impl Player {
    /// Replace whatever is playing. `pcm16` is 16 kHz mono, resampled here.
    pub fn play(&mut self, pcm16: &[i16]) -> Result<(), String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| "нет выхода по умолчанию".to_string())?;
        let config = device
            .default_output_config()
            .map_err(|err| format!("выход: {err}"))?;
        let rate = config.sample_rate().0.max(1);
        let samples: Vec<f32> = pcm16
            .iter()
            .map(|sample| *sample as f32 / f32::from(i16::MAX))
            .collect();
        let prepared = wav::resample(&samples, wav::SAMPLE_RATE, rate);
        if prepared.is_empty() {
            return Err("нечего воспроизводить".to_string());
        }
        let stream = build_stream(&device, &config, Arc::new(Mutex::new(Clip {
            samples: prepared.clone(),
            pos: 0,
        })))?;
        stream
            .play()
            .map_err(|err| format!("воспроизведение: {err}"))?;
        self.generation += 1;
        let generation = self.generation;
        *self.stream.lock().expect("stream") = Some((generation, SendStream(stream)));
        let slot = Arc::clone(&self.stream);
        let millis = (prepared.len() as f64 / f64::from(rate) * 1000.0).round() as u64;
        thread::Builder::new()
            .name("dictator-playback".into())
            .spawn(move || {
                thread::sleep(Duration::from_millis(millis + 250));
                let mut slot = slot.lock().expect("stream");
                if slot.as_ref().is_some_and(|(own, _)| *own == generation) {
                    *slot = None;
                }
            })
            .map_err(|err| format!("поток воспроизведения: {err}"))?;
        Ok(())
    }
}

fn build_stream(
    device: &Device,
    config: &SupportedStreamConfig,
    clip: Arc<Mutex<Clip>>,
) -> Result<Stream, String> {
    let err_fn = |err| eprintln!("dictator: playback stream error: {err}");
    let stream_config: StreamConfig = config.clone().into();
    let stream = match config.sample_format() {
        SampleFormat::F32 => device.build_output_stream(
            &stream_config,
            move |data: &mut [f32], _| fill(data, &clip),
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            &stream_config,
            move |data: &mut [i16], _| {
                let mut converted = vec![0.0_f32; data.len()];
                fill(&mut converted, &clip);
                for (slot, value) in data.iter_mut().zip(converted) {
                    *slot = (value.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I32 => device.build_output_stream(
            &stream_config,
            move |data: &mut [i32], _| {
                let mut converted = vec![0.0_f32; data.len()];
                fill(&mut converted, &clip);
                for (slot, value) in data.iter_mut().zip(converted) {
                    *slot = (value.clamp(-1.0, 1.0) * (i32::MAX as f32)) as i32;
                }
            },
            err_fn,
            None,
        ),
        other => return Err(format!("неподдерживаемый формат выхода: {other}")),
    };
    stream.map_err(|err| format!("поток выхода: {err}"))
}

fn fill(data: &mut [f32], clip: &Mutex<Clip>) {
    let mut clip = clip.lock().expect("clip");
    for slot in data.iter_mut() {
        if clip.pos < clip.samples.len() {
            *slot = clip.samples[clip.pos];
            clip.pos += 1;
        } else {
            *slot = 0.0;
        }
    }
}