//! An iPhone on this browser's WebUSB is out of tetherd's reach, so the page
//! captures its screen itself (link/usb/iphone.rs) and decodes the video and
//! sound into generated tracks, as it does for an Android phone's scrcpy.

use futures_channel::{mpsc, oneshot};
use futures_util::StreamExt;
use futures_util::future::{self, Either};
use leptos::task::spawn_local;
use quicktime::Sample;
use web_sys::{MediaStream, MediaStreamTrackGenerator, MediaStreamTrackGeneratorInit, VideoFrame};

use crate::device::player::Player;
use crate::device::speaker::Speaker;
use crate::link::usb::iphone::Held;
use crate::views::screen::{Input, Session, Told};

/// Frames and sound are stamped as they arrive, in microseconds since the
/// epoch, so each frame's lag behind its arrival is what the stats show.
fn now() -> u64 {
    (js_sys::Date::now() * 1000.0) as u64
}

pub(super) fn decoded(held: &Held, input: mpsc::UnboundedSender<Input>) -> Result<Session, String> {
    let mut samples = held.watch()?;
    let generator = MediaStreamTrackGenerator::new(&MediaStreamTrackGeneratorInit::new("video"))
        .map_err(|_| "screen failed: no track generator in this browser".to_owned())?;
    let writer = generator
        .writable()
        .get_writer()
        .map_err(|_| "screen failed: no track writer".to_owned())?;
    let speaker = Speaker::start().ok_or_else(|| "screen failed: no sound decoder".to_owned())?;
    let stream = MediaStream::new_with_tracks(&js_sys::Array::of2(&generator, &speaker.track))
        .map_err(|_| "screen failed: no stream".to_owned())?;
    let (told, heard) = mpsc::unbounded();
    let (kept, left) = oneshot::channel::<()>();
    let mut player = Player::new(
        {
            let told = told.clone();

            move |frame: VideoFrame| {
                let behind = js_sys::Date::now() - frame.timestamp() / 1000.0;

                // The track takes ownership of the frame and closes it.
                let _ = writer.write_with_chunk(&frame);
                let _ = told.unbounded_send(Told::Shown { behind });
            }
        },
        {
            let told = told.clone();

            move |_| {
                let failed = "screen failed: the video could not be decoded".to_owned();
                let _ = told.unbounded_send(Told::Ended(Some(failed)));
            }
        },
    );

    spawn_local(async move {
        let mut left = left;
        let ended = loop {
            let next = std::pin::pin!(samples.next());
            let sample = match future::select(next, &mut left).await {
                Either::Left((Some(Ok(sample)), _)) => sample,
                Either::Left((Some(Err(error)), _)) => break Some(error),
                _ => break None,
            };

            match &*sample {
                Sample::Codec(codec) => {
                    player.start(codec);

                    let _ = told.unbounded_send(Told::Codec(codec.clone()));
                }
                Sample::Video { key, data, .. } => {
                    let _ = told.unbounded_send(Told::Received(data.len()));

                    player.decode(*key, now(), data);
                }
                Sample::Sound { data, .. } => speaker.pcm(now(), data),
            }
        };

        player.close();
        let _ = told.unbounded_send(Told::Ended(ended));
    });

    Ok(Session {
        stream,
        input,
        told: heard,
        kept: Box::new(kept),
    })
}
