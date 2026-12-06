use std::cell::Cell;

use js_sys::{Float32Array, Uint8Array};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    AudioData, AudioDataInit, AudioDecoder, AudioDecoderConfig, AudioDecoderInit, EncodedAudioChunk,
    AudioSampleFormat, EncodedAudioChunkInit, EncodedAudioChunkType, MediaStreamTrackGenerator,
    MediaStreamTrackGeneratorInit, WritableStreamDefaultWriter,
};

pub(super) struct Speaker {
    decoder: AudioDecoder,
    /// The frames given to [`Speaker::pcm`] so far, which place the next.
    played: Cell<u64>,
    writer: WritableStreamDefaultWriter,
    pub(super) track: MediaStreamTrackGenerator,
    _heard: Closure<dyn Fn(AudioData)>,
    _failed: Closure<dyn Fn(JsValue)>,
}

impl Speaker {
    pub(super) fn start() -> Option<Speaker> {
        let track =
            MediaStreamTrackGenerator::new(&MediaStreamTrackGeneratorInit::new("audio")).ok()?;
        let writer = track.writable().get_writer().ok()?;
        // The track takes ownership of each `AudioData` and closes it.
        let heard = {
            let writer = writer.clone();

            Closure::new(move |sound: AudioData| {
                let _ = writer.write_with_chunk(&sound);
            })
        };

        // A packet that fails to decode is left as a gap in the sound.
        let failed = Closure::new(|_: JsValue| {});
        let init = AudioDecoderInit::new(
            failed.as_ref().unchecked_ref(),
            heard.as_ref().unchecked_ref(),
        );
        let decoder = AudioDecoder::new(&init).ok()?;

        // scrcpy sends 48 kHz stereo Opus.
        decoder
            .configure(&AudioDecoderConfig::new("opus", 2, 48_000))
            .ok()?;

        Some(Speaker {
            decoder,
            played: Cell::new(0),
            writer,
            track,
            _heard: heard,
            _failed: failed,
        })
    }

    pub(super) fn decode(&self, time: u64, data: &[u8]) {
        // SAFETY: as for the video, the chunk copies the view before anything
        // here can allocate.
        let data = unsafe { Uint8Array::view(data) };
        // Every Opus packet decodes on its own.
        let init = EncodedAudioChunkInit::new(&data, 0, EncodedAudioChunkType::Key);

        init.set_timestamp_f64(time as f64);

        if let Ok(chunk) = EncodedAudioChunk::new(&init) {
            let _ = self.decoder.decode(&chunk);
        }
    }
}

impl Speaker {
    /// Plays 16-bit stereo PCM at 48 kHz, interleaved and little-endian, as
    /// an iPhone's QuickTime capture sends it. It is handed on as the Opus
    /// decoder's output is, 32-bit float with each channel whole, on a
    /// timeline of its own from zero, since that is the form the track was
    /// seen to play.
    pub(super) fn pcm(&self, data: &[u8]) {
        let samples: Vec<f32> = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|sample| f32::from(i16::from_le_bytes(*sample)) / 32_768.0)
            .collect();
        let frames = samples.len() / 2;
        let planar: Vec<f32> = (0..2)
            .flat_map(|channel| samples.iter().skip(channel).step_by(2).take(frames))
            .copied()
            .collect();
        let played = self.played.get();
        let init = AudioDataInit::new(
            &Float32Array::from(planar.as_slice()),
            AudioSampleFormat::F32Planar,
            2,
            frames as u32,
            48_000.0,
            0,
        );

        init.set_timestamp_f64((played * 1_000_000 / 48_000) as f64);
        self.played.set(played + frames as u64);

        // The track takes ownership of the `AudioData` and closes it.
        if let Ok(sound) = AudioData::new(&init) {
            let _ = self.writer.write_with_chunk(&sound);
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        let _ = self.decoder.close();
        let _ = self.writer.close();
    }
}
