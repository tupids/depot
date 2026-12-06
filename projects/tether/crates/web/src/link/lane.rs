//! A media channel is a DataChannel of its own for a job that moves a lot of
//! data, so the control channel never waits behind it. The first message says
//! what the channel is for. Dropping a lane closes it, which ends the job.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use futures_channel::mpsc;
use futures_util::StreamExt as _;
use protocol::{Gather, Media, encode};
use web_sys::{RtcDataChannel, RtcDataChannelState, RtcDataChannelType};

use super::Link;
use super::heard::{Heard, bytes, ends};
use super::relay::{HIGH, LOW};

pub(crate) struct Lane {
    channel: RtcDataChannel,
    /// The parts waiting for room on the channel, which go out as it opens and
    /// drains.
    queued: Rc<RefCell<VecDeque<Vec<u8>>>>,
    came: RefCell<mpsc::UnboundedReceiver<Vec<u8>>>,
    _heard: Heard,
}

impl Link {
    pub(crate) fn lane(self, media: &Media) -> Option<Lane> {
        let pc = self.peer()?;
        let channel = pc.create_data_channel(protocol::MEDIA);

        channel.set_binary_type(RtcDataChannelType::Arraybuffer);

        let queued: Rc<RefCell<VecDeque<Vec<u8>>>> = Rc::default();
        let (to, came) = mpsc::unbounded();
        let to = Rc::new(RefCell::new(Some(to)));
        let gather = RefCell::new(Gather::default());
        let mut heard = Heard::new(&channel);
        let opened = channel.clone();
        let waiting = queued.clone();

        channel.set_buffered_amount_low_threshold(LOW);
        heard.on("open", move |_| pump(&opened, &waiting));

        let drained = channel.clone();
        let waiting = queued.clone();

        heard.on("bufferedamountlow", move |_| pump(&drained, &waiting));

        let gone = to.clone();
        let ending = channel.clone();

        heard.on("message", move |event| {
            // tetherd leaves closing the DataChannel to the page.
            if ends(&event) {
                ending.close();
                drop(gone.take());

                return;
            }

            let Some(part) = bytes(&event) else {
                return;
            };

            if let Some(whole) = gather.borrow_mut().add(&part)
                && let Some(to) = &*gone.borrow()
            {
                let _ = to.unbounded_send(whole);
            }
        });

        // Dropping the sender ends the stream for whoever waits on it.
        heard.on("close", move |_| drop(to.take()));

        let lane = Lane {
            channel,
            queued,
            came: RefCell::new(came),
            _heard: heard,
        };

        lane.send(&encode(media));

        Some(lane)
    }
}

impl Lane {
    /// Returns false once the channel has closed.
    pub(crate) fn send(&self, message: &[u8]) -> bool {
        if matches!(
            self.channel.ready_state(),
            RtcDataChannelState::Closing | RtcDataChannelState::Closed
        ) {
            return false;
        }

        self.queued.borrow_mut().extend(protocol::parts(message));
        pump(&self.channel, &self.queued);

        true
    }

    /// Waiting for a message does not hold up sending on the lane meanwhile.
    pub(crate) async fn next(&self) -> Option<Vec<u8>> {
        std::future::poll_fn(|context| self.came.borrow_mut().poll_next_unpin(context)).await
    }

    /// The stream of messages received after this call. Holding it does not
    /// keep the channel open.
    pub(crate) fn heard(&self) -> mpsc::UnboundedReceiver<Vec<u8>> {
        std::mem::replace(&mut *self.came.borrow_mut(), mpsc::unbounded().1)
    }
}

/// Sends the queued parts while the channel has room. Chromium refuses a send
/// once about 16 MB is buffered, and a part it refuses is lost, which leaves
/// tetherd waiting for the rest of a large message such as an app's package.
fn pump(channel: &RtcDataChannel, queued: &RefCell<VecDeque<Vec<u8>>>) {
    if channel.ready_state() != RtcDataChannelState::Open {
        return;
    }

    let mut queued = queued.borrow_mut();

    while channel.buffered_amount() <= HIGH
        && let Some(part) = queued.pop_front()
    {
        let _ = channel.send_with_u8_array(&part);
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        self.channel.close();
    }
}
