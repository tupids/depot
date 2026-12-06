//! The phone's assertion agent holds a power assertion for a host, as it
//! does for iTunes while it syncs. The message is pymobiledevice3's
//! (pymobiledevice3/services/power_assertion.py).

use anyhow::{Result, anyhow, bail};
use idevice::{Idevice, ReadWrite};
use plist::{Dictionary, Value};

use crate::phone::LABEL;

/// [`hold`] takes this service's stream with its TLS done.
pub const SERVICE: &str = "com.apple.mobile.assertion_agent";

fn failed(error: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("awake failed: {error}")
}

/// Keeps the screen from dimming and locking for `seconds`. The assertion
/// is the agent's, so it may outlast the returned connection.
pub async fn hold(stream: Box<dyn ReadWrite>, seconds: u64) -> Result<Idevice> {
    let mut agent = Idevice::new(stream, LABEL);
    let message = Dictionary::from_iter([
        ("CommandKey", Value::from("CommandCreateAssertion")),
        ("AssertionTypeKey", Value::from("PreventUserIdleDisplaySleep")),
        ("AssertionNameKey", Value::from("tether")),
        ("AssertionTimeoutKey", Value::from(seconds)),
    ]);
    let mut xml = Vec::new();

    plist::to_writer_xml(&mut xml, &Value::Dictionary(message)).map_err(failed)?;

    let length = u32::try_from(xml.len()).map_err(failed)?;

    agent
        .send_raw(&[length.to_be_bytes().as_slice(), &xml].concat())
        .await
        .map_err(failed)?;

    let length = agent.read_raw(4).await.map_err(failed)?;
    let length = u32::from_be_bytes(length.try_into().map_err(|_| failed("a cut reply"))?);
    let reply: Dictionary =
        plist::from_bytes(&agent.read_raw(length as usize).await.map_err(failed)?)
            .map_err(failed)?;

    if let Some(error) = reply.get("Error") {
        bail!("awake failed: {error:?}");
    }

    Ok(agent)
}
