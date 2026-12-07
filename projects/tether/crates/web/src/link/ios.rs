//! tetherd performs each operation with the phone's pair record. An opened
//! service's stream comes back on the operation's channel, which the `ios`
//! crate reads as a pipe.

use futures_util::StreamExt;
use ios::idevice::ReadWrite;
use ios::perform::{Done, perform};
use ios::phone::Phone;
use futures_channel::mpsc;
use ios::pipe::{carry, pipe};
use leptos::task::spawn_local;
use protocol::{DeviceId, IosOperation, Media, access, own};

use super::Link;

type Answer = Result<Vec<u8>, String>;

impl Link {
    /// Any TLS on the stream is already done. A phone on this browser's
    /// WebUSB is reached through its own usbmux, any other through tetherd.
    pub(crate) async fn ios_open(
        self,
        device: DeviceId,
        service: &str,
    ) -> Result<Box<dyn ReadWrite>, String> {
        if let Some(held) = self.held_iphone(&device.serial()) {
            let phone = Phone::new(held.mux, held.record);
            let operation = IosOperation::Open {
                service: service.to_owned(),
            };

            return match perform(&phone, &operation).await {
                Ok(Done::Stream(stream)) => Ok(stream),
                Ok(_) => Err("ios failed: no stream".to_owned()),
                Err(error) => Err(format!("{error:#}")),
            };
        }

        let operation = IosOperation::Open {
            service: service.to_owned(),
        };
        let Some(lane) = self.lane(&Media::Ios { device, operation }) else {
            return Err("ios failed: not connected to the server".to_owned());
        };
        let Some(first) = lane.next().await else {
            return Err("ios failed: connection to the server lost".to_owned());
        };

        access::<Answer>(&first)
            .map(own::<Answer>)
            .map_err(|error| format!("ios failed: {error}"))??;

        let (pipe, far) = pipe();
        let mut heard = lane.heard();
        let incoming = far.incoming;
        let mut outgoing = far.outgoing;

        spawn_local(async move {
            while let Some(message) = heard.next().await {
                if incoming.unbounded_send(message).is_err() {
                    break;
                }
            }
        });

        // Dropping the stream ends this task, and the lane with it, which
        // closes the channel.
        spawn_local(async move {
            while let Some(data) = outgoing.next().await {
                if !lane.send(&data) {
                    break;
                }
            }
        });

        Ok(Box::new(pipe))
    }

    /// Installs the developer disk image on an iPhone this browser holds,
    /// which its developer services such as Instruments need. Only tetherd
    /// reaches Apple's signing server and keeps the image, so the page
    /// carries the phone's CoreDeviceProxy service to it (`Media::Mount`).
    /// tetherd logs how it went.
    pub(crate) async fn mount_ddi(self, device: DeviceId) {
        let Ok(tunnel) = self.ios_open(device.clone(), ios::input::TUNNEL).await else {
            return;
        };
        let Some(lane) = self.lane(&Media::Mount { device }) else {
            return;
        };
        let (outgoing, mut sent) = mpsc::unbounded::<Vec<u8>>();
        let sending = async {
            while let Some(data) = sent.next().await {
                if !lane.send(&data) {
                    break;
                }
            }
        };

        futures_util::future::select(
            std::pin::pin!(carry(tunnel, outgoing, lane.heard())),
            std::pin::pin!(sending),
        )
        .await;
    }
}
