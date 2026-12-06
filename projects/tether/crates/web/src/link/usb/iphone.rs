//! An iPhone on this browser's WebUSB. The page runs usbmux over the phone's
//! usbmux interface and pairs with it itself, as tetherd does over its own USB
//! (crates/server/src/iphone/usb.rs), so the pair record stays in this browser.
//! It also captures the screen over the QuickTime interface, as tetherd's
//! crates/server/src/iphone/screen.rs does.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_channel::mpsc;
use futures_util::StreamExt;
use futures_util::future::{self, Either};
use ios::display::Display;
use ios::lockdown::{self, Description, Pairing};
use ios::phone::Phone;
use ios::usb::{APPLE, PHONES, USBMUX};
use ios::usbmux::Mux;
use js_sys::Uint8Array;
use leptos::prelude::*;
use leptos::task::spawn_local;
use quicktime::{Frames, Sample, Session};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_time::Instant;
use web_sys::{
    UsbAlternateInterface, UsbConfiguration, UsbControlTransferParameters, UsbDevice, UsbDirection,
    UsbEndpoint, UsbEndpointType, UsbInTransferResult, UsbInterface, UsbRecipient, UsbRequestType,
    UsbTransferStatus,
};

use crate::app::{keep, kept};
use crate::link::relay::Failed;
use crate::util::sleep;

/// The phone sends up to this much in one transfer.
const READ_SIZE: u32 = 64 * 1024;
const ASKING: Duration = Duration::from_secs(1);
/// This browser's host id and system id, as lockdown takes them, kept in the
/// page's storage like the adb key.
const HOST: &str = "ios-host";

/// The QuickTime interface's class and subclass, and the vendor request that
/// shows it (index `ON`) or hides it (`OFF`), as in crates/quicktime/src/usb.rs.
const QUICKTIME: (u8, u8) = (0xff, 0x2a);
const SWITCH: u8 = 0x52;
const ON: u16 = 2;
const OFF: u16 = 0;
const COMING_BACK: Duration = Duration::from_secs(10);
/// A cold start took 4 s (iOS 27.3), as `quicktime::STARTING` allows.
const STARTING: Duration = Duration::from_secs(30);
const LEFTOVER: Duration = Duration::from_secs(3);

pub(super) fn is_iphone(usb: &UsbDevice) -> bool {
    usb.vendor_id() == APPLE && PHONES.contains(&usb.product_id())
}

fn failed(error: &wasm_bindgen::JsValue) -> Failed {
    let said = error
        .dyn_ref::<js_sys::Error>()
        .map(|error| String::from(error.message()))
        .unwrap_or_else(|| format!("{error:?}"));

    Failed::new(format!("usb failed: {said}"))
}

/// The phone with its pair record, from which each service is opened, and
/// its screen.
#[derive(Clone)]
pub(crate) struct Held {
    pub(crate) mux: Mux,
    pub(crate) record: Vec<u8>,
    usb: UsbDevice,
    /// None for a phone that did not switch to QuickTime mode.
    quicktime: Option<Bulk>,
    screen: Rc<RefCell<Screen>>,
}

pub(crate) type Watched = Result<Rc<Sample>, String>;

#[derive(Default)]
struct Screen {
    running: bool,
    /// Handed to each new watcher, since the phone only sends it again when
    /// the video changes shape.
    codec: Option<String>,
    /// A black frame while the phone's screen is off, which a new watcher
    /// starts with.
    black: Option<Rc<Sample>>,
    watchers: Vec<mpsc::UnboundedSender<Watched>>,
}

impl Screen {
    fn send(&mut self, sample: &Rc<Sample>) {
        self.watchers
            .retain(|watcher| watcher.unbounded_send(Ok(sample.clone())).is_ok());
    }
}

impl Held {
    /// The phone's video and sound. One capture runs for as long as the phone
    /// is held and every watcher shares it, since a second session on the same
    /// switch never streams (iOS 27.3, crates/quicktime/src/capture.rs).
    pub(crate) fn watch(&self) -> Result<mpsc::UnboundedReceiver<Watched>, String> {
        let bulk = self
            .quicktime
            .clone()
            .ok_or_else(|| "screen failed: the phone did not switch to QuickTime mode".to_owned())?;
        let (watcher, watched) = mpsc::unbounded();
        let mut screen = self.screen.borrow_mut();

        if let Some(codec) = &screen.codec {
            let _ = watcher.unbounded_send(Ok(Rc::new(Sample::Codec(codec.clone()))));
        }

        if let Some(black) = &screen.black {
            let _ = watcher.unbounded_send(Ok(black.clone()));
        }

        screen.watchers.push(watcher);

        if !screen.running {
            screen.running = true;
            spawn_local(capture(self.clone(), bulk));
        }

        Ok(watched)
    }

    fn phone(&self) -> Phone<Mux> {
        Phone::new(self.mux.clone(), self.record.clone())
    }
}

async fn capture(held: Held, bulk: Bulk) {
    let ended = captured(&held, &bulk).await;
    let mut screen = held.screen.borrow_mut();

    screen.running = false;
    screen.codec = None;
    screen.black = None;

    for watcher in screen.watchers.drain(..) {
        let _ = watcher.unbounded_send(Err(ended.clone()));
    }
}

enum Next {
    Sample(anyhow::Result<Sample>),
    Dark,
    Changed,
}

/// The time a capture may go without a frame before the phone's screen is
/// taken to be off, as in tetherd's crates/server/src/iphone/screen.rs. With
/// it on, frames come at once.
const DARK: Duration = Duration::from_millis(1500);

/// Until its first unlock since it started, a phone opens no notification
/// proxy, so a watch of its display is tried again at this interval.
const WATCH_AGAIN: Duration = Duration::from_secs(5);

/// Runs until the capture fails, with the reason. A phone whose screen is
/// off sends no frames, so it is woken once if none come at first, and a
/// black frame is shown when its screen goes off, as tetherd does.
async fn captured(held: &Held, bulk: &Bulk) -> String {
    let usb = &held.usb;
    let mut session = match claim(usb, bulk).await {
        Ok(()) => Session::new(bulk.reads(usb), bulk.writes(usb)),
        Err(error) => return format!("screen {error:?}"),
    };
    // Only the outcome is kept, since the losing future still borrows the
    // session.
    let opened = match future::select(
        std::pin::pin!(session.opened()),
        std::pin::pin!(sleep(STARTING)),
    )
    .await
    {
        Either::Left((opened, _)) => opened.map_err(|error| format!("screen failed: {error:#}")),
        Either::Right(_) => Err("screen failed: the phone never answered".to_owned()),
    };

    if let Err(error) = opened {
        return error;
    }

    let mut changes = changes(held.phone());
    let mut frames = Frames::default();
    let mut dark = Some(Box::pin(sleep(DARK)));
    // True after a black frame until the phone's next key frame, since its
    // frames before that refer to frames the black one ended.
    let mut waiting = false;

    loop {
        let event = async {
            let dark = async {
                match &mut dark {
                    Some(dark) => dark.as_mut().await,
                    None => future::pending().await,
                }
            };
            let changed = async {
                if changes.next().await.is_none() {
                    future::pending::<()>().await;
                }
            };

            match future::select(std::pin::pin!(dark), std::pin::pin!(changed)).await {
                Either::Left(_) => Next::Dark,
                Either::Right(_) => Next::Changed,
            }
        };
        let next = match future::select(std::pin::pin!(session.next()), std::pin::pin!(event)).await
        {
            Either::Left((sample, _)) => Next::Sample(sample),
            Either::Right((event, _)) => event,
        };

        match next {
            Next::Dark => {
                dark = None;

                let phone = held.phone();

                // The press may do nothing, as tetherd's `wake` explains.
                spawn_local(async move {
                    let _ = ios::input::press(&phone, ios::input::Button::Power).await;
                });
            }
            Next::Changed => {
                // It went off if frames were coming. Coming on needs nothing:
                // the phone's next key frame shows it again.
                if frames.went_off(Instant::now())
                    && let Some(data) = session.black()
                {
                    let black = Rc::new(Sample::Video {
                        key: true,
                        time: None,
                        data,
                    });
                    let mut screen = held.screen.borrow_mut();

                    waiting = true;
                    screen.black = Some(black.clone());
                    screen.send(&black);
                }
            }
            Next::Sample(Err(error)) => return format!("screen failed: {error:#}"),
            Next::Sample(Ok(sample)) => {
                let mut screen = held.screen.borrow_mut();

                match &sample {
                    Sample::Codec(codec) => screen.codec = Some(codec.clone()),
                    Sample::Video { key, .. } => {
                        if waiting && !key {
                            continue;
                        }

                        waiting = false;
                        dark = None;
                        frames.came(Instant::now());
                        screen.black = None;
                    }
                    Sample::Sound { .. } => {}
                }

                screen.send(&Rc::new(sample));
            }
        }
    }
}

/// Each change to the phone's display, until the receiver is dropped.
fn changes(phone: Phone<Mux>) -> mpsc::UnboundedReceiver<()> {
    let (sender, changes) = mpsc::unbounded();

    spawn_local(async move {
        while !sender.is_closed() {
            if let Ok(mut display) = Display::watch(&phone).await {
                while display.changed().await.is_ok() {
                    if sender.unbounded_send(()).is_err() {
                        return;
                    }
                }
            }

            sleep(WATCH_AGAIN).await;
        }
    });

    changes
}

/// The transfer in flight is kept between reads, since the capture races its
/// reads against timers, and a transfer dropped there would lose its data.
struct Reads {
    device: UsbDevice,
    endpoint: u8,
    pending: Option<JsFuture<UsbInTransferResult>>,
}

impl Reads {
    async fn transfer(&mut self) -> anyhow::Result<Vec<u8>> {
        let device = &self.device;
        let endpoint = self.endpoint;
        let pending = self
            .pending
            .get_or_insert_with(|| JsFuture::from(device.transfer_in(endpoint, READ_SIZE)));
        let result = pending.await;

        self.pending = None;

        let result = result.map_err(|error| anyhow::anyhow!("{}", failed(&error)))?;

        if result.status() != UsbTransferStatus::Ok {
            anyhow::bail!("usb failed: {:?}", result.status());
        }

        Ok(result
            .data()
            .map(|data| {
                Uint8Array::new_with_byte_offset_and_length(
                    &data.buffer(),
                    data.byte_offset() as u32,
                    data.byte_length() as u32,
                )
                .to_vec()
            })
            .unwrap_or_default())
    }
}

impl ios::usb::Inward for Reads {
    async fn read(&mut self) -> anyhow::Result<Vec<u8>> {
        self.transfer().await
    }
}

impl quicktime::Inward for Reads {
    async fn read(&mut self) -> anyhow::Result<Vec<u8>> {
        self.transfer().await
    }
}

struct Writes {
    device: UsbDevice,
    endpoint: u8,
    packet: usize,
}

impl Writes {
    async fn transfer(&mut self, data: Vec<u8>) -> anyhow::Result<()> {
        let sending = self
            .device
            .transfer_out_with_u8_slice(self.endpoint, &data)
            .map_err(|error| anyhow::anyhow!("{}", failed(&error)))?;

        JsFuture::from(sending)
            .await
            .map_err(|error| anyhow::anyhow!("{}", failed(&error)))?;

        Ok(())
    }
}

impl ios::usb::Outward for Writes {
    async fn write(&mut self, data: Vec<u8>) -> anyhow::Result<()> {
        self.transfer(data).await
    }

    fn packet_size(&self) -> usize {
        self.packet
    }
}

impl quicktime::Outward for Writes {
    // A transfer is queued as soon as it is asked for, so it is not waited
    // on. The capture races its reads against timers, and a reply cut short
    // there would be lost, and a lost NEED stops the phone's frames for good.
    async fn write(&mut self, data: Vec<u8>) -> anyhow::Result<()> {
        let sending = self
            .device
            .transfer_out_with_u8_slice(self.endpoint, &data)
            .map_err(|error| anyhow::anyhow!("{}", failed(&error)))?;

        spawn_local(async move {
            let _ = JsFuture::from(sending).await;
        });

        Ok(())
    }
}

/// An interface's bulk endpoints, and the OUT one's packet size.
#[derive(Clone)]
struct Bulk {
    interface: u8,
    alternate: u8,
    inward: u8,
    outward: u8,
    packet: usize,
}

impl Bulk {
    /// The first alternate setting in `configuration` whose class, subclass
    /// and protocol `fits` takes.
    fn find(configuration: &UsbConfiguration, fits: impl Fn((u8, u8, u8)) -> bool) -> Option<Self> {
        for interface in configuration.interfaces() {
            let interface: UsbInterface = interface.unchecked_into();

            for alternate in interface.alternates() {
                let alternate: UsbAlternateInterface = alternate.unchecked_into();
                let kind = (
                    alternate.interface_class(),
                    alternate.interface_subclass(),
                    alternate.interface_protocol(),
                );

                if !fits(kind) {
                    continue;
                }

                let mut inward = None;
                let mut outward = None;

                for endpoint in alternate.endpoints() {
                    let endpoint: UsbEndpoint = endpoint.unchecked_into();

                    if endpoint.type_() != UsbEndpointType::Bulk {
                        continue;
                    }

                    match endpoint.direction() {
                        UsbDirection::In => inward = Some(endpoint.endpoint_number()),
                        UsbDirection::Out => {
                            outward = Some((endpoint.endpoint_number(), endpoint.packet_size()));
                        }
                        _ => {}
                    }
                }

                let inward = inward?;
                let (outward, packet) = outward?;

                return Some(Self {
                    interface: interface.interface_number(),
                    alternate: alternate.alternate_setting(),
                    inward,
                    outward,
                    packet: packet as usize,
                });
            }
        }

        None
    }

    fn usbmux(configuration: &UsbConfiguration) -> Option<Self> {
        Self::find(configuration, |kind| kind == USBMUX)
    }

    fn quicktime(configuration: &UsbConfiguration) -> Option<Self> {
        Self::find(configuration, |(class, subclass, _)| {
            (class, subclass) == QUICKTIME
        })
    }

    fn reads(&self, usb: &UsbDevice) -> Reads {
        Reads {
            device: usb.clone(),
            endpoint: self.inward,
            pending: None,
        }
    }

    fn writes(&self, usb: &UsbDevice) -> Writes {
        Writes {
            device: usb.clone(),
            endpoint: self.outward,
            packet: self.packet,
        }
    }
}

fn configurations(usb: &UsbDevice) -> impl Iterator<Item = UsbConfiguration> {
    usb.configurations()
        .into_iter()
        .map(|configuration| configuration.unchecked_into())
}

fn shows_quicktime(usb: &UsbDevice) -> bool {
    configurations(usb).any(|configuration| Bulk::quicktime(&configuration).is_some())
}

async fn claim(usb: &UsbDevice, bulk: &Bulk) -> Result<(), Failed> {
    JsFuture::from(usb.claim_interface(bulk.interface))
        .await
        .map_err(|error| failed(&error))?;

    if bulk.alternate != 0 {
        JsFuture::from(usb.select_alternate_interface(bulk.interface, bulk.alternate))
            .await
            .map_err(|error| failed(&error))?;
    }

    Ok(())
}

async fn open_usb(usb: &UsbDevice) -> Result<(), Failed> {
    if usb.opened() {
        return Ok(());
    }

    JsFuture::from(usb.open())
        .await
        .map(drop)
        .map_err(|error| failed(&error))
}

/// The phone drops off the bus at once, so the request reads as failed
/// although the switch happened. Switching off also needs a reset, or the
/// phone keeps listing the configuration (crates/quicktime/src/usb.rs).
async fn switch(usb: &UsbDevice, index: u16) {
    let _ = JsFuture::from(usb.control_transfer_out(&switching(index))).await;

    if index == OFF {
        let _ = JsFuture::from(usb.reset()).await;
    }
}

fn switching(index: u16) -> UsbControlTransferParameters {
    UsbControlTransferParameters::new(index, UsbRecipient::Device, SWITCH, UsbRequestType::Vendor, 0)
}

/// The phone after a switch, which the browser lists as a new device with
/// the same serial number.
async fn back(serial: &str, quicktime: bool) -> Result<UsbDevice, Failed> {
    let usb = window().navigator().usb();
    let tries = COMING_BACK.as_millis() / 250;

    for _ in 0..tries {
        sleep(Duration::from_millis(250)).await;

        let Ok(allowed) = JsFuture::from(usb.get_devices()).await else {
            continue;
        };
        let came = js_sys::Array::from(&allowed)
            .into_iter()
            .map(|device| device.unchecked_into::<UsbDevice>())
            .find(|device| {
                device.serial_number().as_deref() == Some(serial)
                    && shows_quicktime(device) == quicktime
            });

        if let Some(came) = came {
            return Ok(came);
        }
    }

    Err(Failed::new(
        "usb failed: the phone did not come back after switching QuickTime mode".to_owned(),
    ))
}

/// Puts the phone in QuickTime mode, as tetherd's `quicktime::ready` does,
/// so usbmux runs on the configuration that also has the screen and the
/// capture starts without the phone dropping off the bus. A phone already in
/// it was left there by a host that never switched it off, and may hold that
/// host's session open, which stops any other. That session is ended and the
/// phone switched off and on.
async fn ready(usb: UsbDevice) -> Result<UsbDevice, Failed> {
    let serial = usb.serial_number().unwrap_or_default();

    open_usb(&usb).await?;

    let usb = if shows_quicktime(&usb) {
        end_leftover(&usb).await;
        switch(&usb, OFF).await;

        let usb = back(&serial, false).await?;

        open_usb(&usb).await?;
        usb
    } else {
        usb
    };

    switch(&usb, ON).await;

    let usb = back(&serial, true).await?;

    open_usb(&usb).await?;

    Ok(usb)
}

async fn end_leftover(usb: &UsbDevice) {
    let Some((value, bulk)) = configurations(usb).find_map(|configuration| {
        Some((
            configuration.configuration_value(),
            Bulk::quicktime(&configuration)?,
        ))
    }) else {
        return;
    };

    if JsFuture::from(usb.select_configuration(value)).await.is_err()
        || claim(usb, &bulk).await.is_err()
    {
        return;
    }

    let session = Session::new(bulk.reads(usb), bulk.writes(usb));
    let ended = std::pin::pin!(session.end_leftover());
    let _ = future::select(ended, std::pin::pin!(sleep(LEFTOVER))).await;
}

/// Switching the phone out of QuickTime mode gives its sound back to its
/// own speaker. True if it was switched, which also let go of it.
pub(super) async fn release(usb: &UsbDevice) -> bool {
    if !in_quicktime(usb) {
        return false;
    }

    switch(usb, OFF).await;

    true
}

/// For a page that is going away and cannot wait. The switch is asked for
/// at once, and the reset that has to follow it only goes out if the page
/// lives that long. A phone left switched on is cycled when it is next
/// taken (`ready`).
pub(super) fn release_now(usb: &UsbDevice) {
    if !in_quicktime(usb) {
        return;
    }

    let asked = usb.control_transfer_out(&switching(OFF));
    let usb = usb.clone();

    spawn_local(async move {
        let _ = JsFuture::from(asked).await;
        let _ = JsFuture::from(usb.reset()).await;
    });
}

fn in_quicktime(usb: &UsbDevice) -> bool {
    usb.opened()
        && usb
            .configuration()
            .is_some_and(|active| Bulk::quicktime(&active).is_some())
}

/// The phone as opened, which a switch to QuickTime mode makes a new
/// device.
pub(super) struct Opened {
    pub(super) mux: Mux,
    pub(super) usb: UsbDevice,
    quicktime: Option<Bulk>,
}

impl Opened {
    pub(super) fn held(self, record: Vec<u8>) -> Held {
        Held {
            mux: self.mux,
            record,
            usb: self.usb,
            quicktime: self.quicktime,
            screen: Rc::default(),
        }
    }
}

/// Opens the phone's usbmux and carries it until the phone goes, then calls
/// `gone`. The phone starts in a configuration without usbmux, so it is
/// switched to one with it, as usbmuxd does, and the one that also has
/// QuickTime is taken. Claiming fails
/// while another program, such as usbmuxd or tetherd, holds the phone.
pub(super) async fn open(usb: UsbDevice, gone: impl FnOnce() + 'static) -> Result<Opened, Failed> {
    let usb = ready(usb).await?;
    let place = configurations(&usb)
        .filter_map(|configuration| {
            let usbmux = Bulk::usbmux(&configuration)?;

            Some((
                configuration.configuration_value(),
                usbmux,
                Bulk::quicktime(&configuration),
            ))
        })
        .max_by_key(|(_, _, quicktime)| quicktime.is_some());
    let Some((value, usbmux, quicktime)) = place else {
        return Err(Failed::new("usb failed: no usbmux interface".to_owned()));
    };

    if usb.configuration().map(|active| active.configuration_value()) != Some(value) {
        JsFuture::from(usb.select_configuration(value))
            .await
            .map_err(|error| failed(&error))?;
    }

    claim(&usb, &usbmux).await?;

    let (mux, packets) = Mux::new();
    let carried = mux.clone();
    let reads = usbmux.reads(&usb);
    let writes = usbmux.writes(&usb);

    spawn_local(async move {
        ios::usb::carry(carried, packets, reads, writes).await;
        gone();
    });

    mux.start()
        .await
        .map_err(|error| Failed::new(format!("{error:#}")))?;

    Ok(Opened {
        mux,
        usb,
        quicktime,
    })
}

/// A random id in the form of a UUID, as lockdown takes host ids.
fn uuid() -> String {
    let mut bytes = [0u8; 16];

    if let Ok(crypto) = window().crypto() {
        let _ = crypto.get_random_values_with_u8_array(&mut bytes);
    }

    let hex: String = bytes.iter().map(|byte| format!("{byte:02X}")).collect();

    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

async fn host_ids() -> (String, String) {
    if let Some(kept) = kept(HOST).await
        && let Some((host, buid)) = kept.split_once('\n')
    {
        return (host.to_owned(), buid.to_owned());
    }

    let host = uuid();
    let buid = uuid();

    keep(HOST, &format!("{host}\n{buid}"));

    (host, buid)
}

fn record_key(udid: &str) -> String {
    format!("ios-pair-{udid}")
}

/// The kept record if the phone still takes it, or a new one once its owner
/// trusts this browser. `asking` is called while the phone asks.
pub(super) async fn pair(mux: &Mux, udid: &str, asking: impl Fn()) -> Result<Vec<u8>, Failed> {
    let key = record_key(udid);

    if let Some(kept) = kept(&key).await
        && let Ok(record) = STANDARD.decode(kept)
        && lockdown::session(mux, &record).await.is_ok()
    {
        return Ok(record);
    }

    let (host, buid) = host_ids().await;

    loop {
        let paired = lockdown::pair(mux, &host, &buid, "tether")
            .await
            .map_err(|error| Failed::new(format!("{error:#}")))?;

        match paired {
            Pairing::Paired(record) => {
                keep(&key, &STANDARD.encode(&record));

                return Ok(record);
            }
            Pairing::Asking | Pairing::Locked => {
                asking();
                sleep(ASKING).await;
            }
            Pairing::Refused => {
                // The phone remembers "Don't Trust" until it is plugged in again.
                return Err(Failed::new(
                    "pair failed: the phone does not trust this browser. Unplug it, plug it back in and tap Trust".to_owned(),
                ));
            }
        }
    }
}

pub(super) async fn describe(mux: &Mux) -> Option<Description> {
    lockdown::describe(mux).await.ok()
}
