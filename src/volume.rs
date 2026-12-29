//! Volume setting and Opus encoding.

use std::path::PathBuf;

use anyhow::Result;
use audiopus::coder::Encoder;
use audiopus::{Application, Bitrate, Channels, SampleRate};

const DEFAULT_PERCENT: u8 = 50;
/// Voice packets are not fragmented, so an encoded frame has to stay small.
const MAX_PACKET: usize = 480;

pub struct Volume {
    percent: u8,
    file: PathBuf,
    encoder: Encoder,
}

/// Squared, because hearing is not linear: 50 % sounds about half as loud.
fn gain(percent: u8) -> f32 {
    (f32::from(percent) / 100.0).powi(2)
}

impl Volume {
    /// Reads the last setting from `file`.
    pub fn load(file: PathBuf) -> Result<Self> {
        let percent = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .filter(|p| *p <= 100)
            .unwrap_or(DEFAULT_PERCENT);
        let mut encoder = Encoder::new(SampleRate::Hz48000, Channels::Stereo, Application::Audio)?;
        encoder.set_bitrate(Bitrate::BitsPerSecond(96_000))?;
        Ok(Self {
            percent,
            file,
            encoder,
        })
    }

    pub fn percent(&self) -> u8 {
        self.percent
    }

    pub fn set(&mut self, percent: u8) {
        self.percent = percent.min(100);
        if let Err(error) = std::fs::write(&self.file, self.percent.to_string()) {
            eprintln!("cannot save the volume: {error}");
        }
    }

    /// Applies the volume to one frame and encodes it.
    pub fn encode(&mut self, mut samples: Vec<i16>) -> Result<Vec<u8>> {
        let gain = gain(self.percent);
        for sample in &mut samples {
            *sample = (f32::from(*sample) * gain) as i16;
        }
        let mut packet = vec![0; MAX_PACKET];
        let length = self.encoder.encode(&samples, &mut packet)?;
        packet.truncate(length);
        Ok(packet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_setting_and_keeps_packets_small() {
        let file = std::env::temp_dir().join(format!("tsmusicbot-volume-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut volume = Volume::load(file.clone()).unwrap();
        assert_eq!(volume.percent(), DEFAULT_PERCENT);
        volume.set(30);
        let mut again = Volume::load(file.clone()).unwrap();
        assert_eq!(again.percent(), 30);
        let noise = (0..1920)
            .map(|i| (i * 7919 % 65536) as u16 as i16)
            .collect();
        assert!(again.encode(noise).unwrap().len() <= MAX_PACKET);
        std::fs::remove_file(file).unwrap();
    }
}
