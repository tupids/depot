use async_trait::async_trait;
use std::pin::pin;
use std::time::Duration;

use futures_channel::{mpsc, oneshot};
use futures_util::StreamExt;
use futures_util::future::{Either, select};
use ios::idevice::Idevice;
use ios::input::{InterfaceOrientation, Orientation, Phase, RotationDirection};
use leptos::prelude::*;
use leptos::task::spawn_local;
use protocol::DeviceId;

use super::tracked::tracked;
use super::{Device, Views};
use crate::link::Link;
use crate::views::camera::Camera;
use crate::views::clipboard::Clipboard;
use crate::views::preferences::Tweaks;
use crate::util::sleep;
use crate::views::screen::{self, Button, Input, Screen, Session, TouchAction, Turned};
use crate::views::shell::Shell;

mod apps;
mod crashes;
mod data;
mod decoded;
mod files;
mod front;
mod instruments;
mod location;
mod logs;
mod media;

#[derive(Clone)]
pub(super) struct Iphone {
    link: Link,
    id: DeviceId,
}

impl Iphone {
    pub(super) fn new(link: Link, id: DeviceId) -> Self {
        Self { link, id }
    }

    /// A lockdown service, with its TLS done by tetherd.
    async fn service(&self, name: &str) -> Result<Idevice, String> {
        let stream = self.link.ios_open(self.id.clone(), name).await?;

        Ok(Idevice::new(stream, ios::phone::LABEL))
    }
}

impl Device for Iphone {
    fn views(&self) -> Signal<Views> {
        Signal::stored(
            Views::APPS
                | Views::LOGS
                | Views::CRASHES
                | Views::DATABASE
                | Views::FILES
                | Views::LOCATION
                | Views::MEDIA,
        )
    }
}

impl Camera for Iphone {}

#[async_trait(?Send)]
impl Shell for Iphone {}

#[async_trait(?Send)]
impl Screen for Iphone {
    fn features(&self) -> screen::Features {
        screen::Features::STREAMS | screen::Features::ROTATES | screen::Features::PHONE_BUTTONS
    }

    async fn start(&self) -> Result<Session, String> {
        let input = input(self.link, self.id.clone());
        let mut session = if let Some(held) = self.link.held_iphone(&self.id.serial()) {
            decoded::decoded(&held, input)?
        } else {
            let tracked = tracked(self.link, &self.id).await?;

            Session {
                stream: tracked.stream,
                input,
                told: tracked.told,
                kept: Box::new((tracked.kept, tracked.lane)),
            }
        };

        session.kept = Box::new((session.kept, awake(self.link, self.id.clone())));

        Ok(session)
    }

    /// The phone has no rotation to hold, so it is turned the quarters
    /// between its screen and `to` as if in the hand. An iPhone cannot be
    /// told to follow its accelerometer, since only its owner can turn
    /// Rotation Lock off.
    async fn turn(&self, to: Option<u16>) -> Result<(), String> {
        let Some(to) = to else {
            return Ok(());
        };
        let from = self.turned().await.map_or(0, |turned| turned.degrees);
        let (direction, times) = match (to + 360 - from) % 360 {
            0 => return Ok(()),
            90 => (RotationDirection::Left, 1),
            180 => (RotationDirection::Left, 2),
            _ => (RotationDirection::Right, 1),
        };
        let tunnel = self.link.ios_open(self.id.clone(), ios::input::TUNNEL).await?;
        let followed = ios::input::rotate(tunnel, direction, times)
            .await
            .map_err(|error| format!("{error:#}"))?;

        if !followed {
            return Err("rotation failed: Rotation Lock is on".to_owned());
        }

        Ok(())
    }

    async fn turned(&self) -> Option<Turned> {
        let stream = self.link.ios_open(self.id.clone(), Orientation::SERVICE).await.ok()?;
        let turned = Orientation::open(stream).get().await.ok()?;

        Some(Turned {
            degrees: degrees(turned),
            auto: None,
        })
    }
}

#[async_trait(?Send)]
impl Tweaks for Iphone {}

#[async_trait(?Send)]
impl Clipboard for Iphone {}

/// Counter-clockwise from upright, as `Turned` counts. Landscape right has
/// the top of the phone to the left, as in `upright`. SpringBoard may not
/// know, and the screen is then taken as upright, as touches are.
fn degrees(turned: InterfaceOrientation) -> u16 {
    match turned {
        InterfaceOrientation::LandscapeRight => 90,
        InterfaceOrientation::PortraitUpsideDown => 180,
        InterfaceOrientation::LandscapeLeft => 270,
        InterfaceOrientation::Portrait | InterfaceOrientation::Unknown => 0,
    }
}

/// Each assertion runs out by itself, so one left by a page that went away
/// lets the phone sleep again soon. It is renewed well before then.
const AWAKE: u64 = 90;
const RENEW: Duration = Duration::from_secs(60);

/// Keeps the phone's screen on while it is shown, until the returned
/// sender is dropped. A phone that refuses is shown all the same.
fn awake(link: Link, id: DeviceId) -> oneshot::Sender<()> {
    let (kept, left) = oneshot::channel::<()>();

    spawn_local(async move {
        let holding = async {
            loop {
                let _held = match link.ios_open(id.clone(), ios::awake::SERVICE).await {
                    Ok(stream) => ios::awake::hold(stream, AWAKE).await.ok(),
                    Err(_) => None,
                };

                sleep(RENEW).await;
            }
        };

        select(pin!(holding), left).await;
    });

    kept
}

/// A phone that refuses input, such as one without Developer Mode, still
/// shows its screen.
fn input(link: Link, id: DeviceId) -> mpsc::UnboundedSender<Input> {
    let (sender, mut inputs) = mpsc::unbounded::<Input>();

    spawn_local(async move {
        let opened = match link.ios_open(id.clone(), ios::input::TUNNEL).await {
            Ok(tunnel) => ios::input::Input::open(tunnel)
                .await
                .map_err(|error| format!("{error:#}")),
            Err(error) => Err(error),
        };
        let Ok(mut input) = opened else {
            return;
        };
        // Without SpringBoard's orientation service every touch is mapped as
        // if the screen were upright.
        let orientation = link
            .ios_open(id.clone(), Orientation::SERVICE)
            .await
            .ok()
            .map(Orientation::open);
        let mut touching = Touching {
            finger: None,
            turned: InterfaceOrientation::Portrait,
            orientation,
            scrolled: None,
        };

        loop {
            // A scroll's finger stays down until the scrolling pauses.
            let sent = match touching.scrolled {
                Some(at) => match select(inputs.next(), pin!(sleep(SCROLLED))).await {
                    Either::Left((sent, _)) => sent,
                    Either::Right(_) => {
                        touching.scrolled = None;

                        let (across, down) = upright(touching.turned, at.0, at.1);

                        if let Err(error) = input.touch(Phase::Up, across, down).await {
                            link.did("input", Some(&id), Err(format!("{error:#}")));

                            break;
                        }

                        continue;
                    }
                },
                None => inputs.next().await,
            };
            let Some(sent) = sent else {
                break;
            };

            if let Err(error) = to_iphone(&mut input, &mut touching, sent).await {
                link.did("input", Some(&id), Err(error));

                break;
            }
        }
    });

    sender
}

fn iphone_button(button: Button) -> Option<ios::input::Button> {
    match button {
        Button::Home => Some(ios::input::Button::Home),
        Button::Power => Some(ios::input::Button::Power),
        Button::VolumeUp => Some(ios::input::Button::VolumeUp),
        Button::VolumeDown => Some(ios::input::Button::VolumeDown),
        Button::Back | Button::Recents => None,
    }
}

struct Touching {
    finger: Option<u32>,
    turned: InterfaceOrientation,
    orientation: Option<Orientation>,
    /// The finger a scroll holds down, on the screen as shown.
    scrolled: Option<(f64, f64)>,
}

/// The screen has no scroll event, so a scroll drags a finger: a tenth of
/// the screen for each notch of a mouse wheel, lifted once no scroll comes
/// for [`SCROLLED`]. The finger moves slowly enough that iOS does not fling.
const NOTCH: f64 = 0.1;
const SCROLLED: Duration = Duration::from_millis(150);

impl Touching {
    /// SpringBoard is asked as each touch starts, since only it knows which
    /// way round a landscape capture is. A portrait capture is upright.
    async fn turn(&mut self, width: u16, height: u16) {
        self.turned = match &mut self.orientation {
            Some(orientation) if width > height => orientation
                .get()
                .await
                .unwrap_or(InterfaceOrientation::Portrait),
            _ => InterfaceOrientation::Portrait,
        };
    }
}

/// Maps a point (0 to 1) on the screen as shown to the upright screen the
/// phone's digitizer uses. Landscape right has the top of the phone to the
/// left, as UIKit's `UIInterfaceOrientationLandscapeRight` does.
fn upright(turned: InterfaceOrientation, x: f64, y: f64) -> (f64, f64) {
    match turned {
        InterfaceOrientation::LandscapeRight => (1.0 - y, x),
        InterfaceOrientation::LandscapeLeft => (y, 1.0 - x),
        InterfaceOrientation::PortraitUpsideDown => (1.0 - x, 1.0 - y),
        InterfaceOrientation::Portrait | InterfaceOrientation::Unknown => (x, y),
    }
}

async fn to_iphone(
    input: &mut ios::input::Input,
    touching: &mut Touching,
    sent: Input,
) -> Result<(), String> {
    let sent = match sent {
        Input::Touch {
            action,
            pointer,
            x,
            y,
            width,
            height,
        } => {
            match (action, touching.finger) {
                (TouchAction::Down, None) => touching.finger = Some(pointer),
                (_, Some(down)) if down == pointer => {}
                _ => return Ok(()),
            }

            // The phone takes one finger, so a scroll's lifts first.
            if action == TouchAction::Down
                && let Some((at_x, at_y)) = touching.scrolled.take()
            {
                let (across, down) = upright(touching.turned, at_x, at_y);

                input
                    .touch(Phase::Up, across, down)
                    .await
                    .map_err(|error| format!("{error:#}"))?;
            }

            if matches!(action, TouchAction::Up | TouchAction::Cancel) {
                touching.finger = None;
            }

            // The capture turns with the interface.
            if action == TouchAction::Down {
                touching.turn(width, height).await;
            }

            let phase = match action {
                TouchAction::Down => Phase::Down,
                TouchAction::Move => Phase::Move,
                TouchAction::Up | TouchAction::Cancel => Phase::Up,
            };
            let (across, down) = upright(
                touching.turned,
                f64::from(x) / f64::from(width.max(1)),
                f64::from(y) / f64::from(height.max(1)),
            );

            input.touch(phase, across, down).await
        }
        Input::Scroll {
            x,
            y,
            width,
            height,
            dx,
            dy,
        } => {
            if touching.finger.is_some() {
                return Ok(());
            }

            let from = match touching.scrolled {
                Some(at) => at,
                None => {
                    let at = (
                        f64::from(x) / f64::from(width.max(1)),
                        f64::from(y) / f64::from(height.max(1)),
                    );

                    touching.turn(width, height).await;

                    let (across, down) = upright(touching.turned, at.0, at.1);

                    input
                        .touch(Phase::Down, across, down)
                        .await
                        .map_err(|error| format!("{error:#}"))?;
                    at
                }
            };
            // The content follows the finger, so a wheel turned up drags it
            // down.
            let to = (
                from.0 + f64::from(dx) * NOTCH,
                from.1 + f64::from(dy) * NOTCH,
            );
            let inside = (0.0..=1.0).contains(&to.0) && (0.0..=1.0).contains(&to.1);
            let (phase, at) = if inside {
                touching.scrolled = Some(to);

                (Phase::Move, to)
            } else {
                // The next scroll starts again under the pointer.
                touching.scrolled = None;

                (Phase::Up, from)
            };
            let (across, down) = upright(touching.turned, at.0, at.1);

            input.touch(phase, across, down).await
        }
        Input::Key { down, code, .. } => input.key(&code, down).await,
        Input::Button(button) => {
            let Some(button) = iphone_button(button) else {
                return Ok(());
            };

            match input.button(button, true).await {
                Ok(()) => input.button(button, false).await,
                failed => failed,
            }
        }
        Input::Hold {
            button,
            down,
            repeat,
        } => match iphone_button(button) {
            Some(button) if repeat == 0 => input.button(button, down).await,
            _ => Ok(()),
        },
        _ => Ok(()),
    };

    sent.map_err(|error| format!("{error:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_point_goes_to_the_upright_screen() {
        // The shown top left corner is the phone's top right when its top is
        // to the left, and its bottom left when its top is to the right.
        assert_eq!(
            upright(InterfaceOrientation::LandscapeRight, 0.0, 0.0),
            (1.0, 0.0)
        );
        assert_eq!(
            upright(InterfaceOrientation::LandscapeLeft, 0.0, 0.0),
            (0.0, 1.0)
        );
        assert_eq!(
            upright(InterfaceOrientation::Portrait, 0.25, 0.75),
            (0.25, 0.75)
        );
    }
}
