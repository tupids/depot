//! Xcode's Instruments services (DVT), reached through the CoreDeviceProxy
//! tunnel ([`crate::input::TUNNEL`]) as on iOS 17 and later. They come from
//! the developer disk image, which tetherd installs (ddi.rs).

use anyhow::{Result, anyhow};
use idevice::ReadWrite;
use idevice::RsdService;
use idevice::dvt::device_info::DeviceInfoClient;
use idevice::dvt::location_simulation::LocationSimulationClient;
use idevice::dvt::message::AuxValue;
use idevice::dvt::process_control::ProcessControlClient;
use idevice::dvt::remote_server::RemoteServerClient;
use idevice::tcp::handle::AdapterHandle;

pub use idevice::dvt::device_info::RunningProcess;

pub struct Instruments {
    server: RemoteServerClient<Box<dyn ReadWrite>>,
    /// Holds the tunnel open.
    _adapter: AdapterHandle,
}

fn failed(error: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("instruments failed: {error}")
}

impl Instruments {
    pub async fn open(tunnel: Box<dyn ReadWrite>) -> Result<Self> {
        let (mut adapter, mut handshake) = crate::input::developer(tunnel).await?;
        let server = RemoteServerClient::connect_rsd(&mut adapter, &mut handshake)
            .await
            .map_err(failed)?;

        Ok(Self {
            server,
            _adapter: adapter,
        })
    }

    /// The phone stops simulating once this connection closes.
    pub async fn put_location(&mut self, latitude: f64, longitude: f64) -> Result<()> {
        let mut location = LocationSimulationClient::new(&mut self.server)
            .await
            .map_err(failed)?;

        location.set(latitude, longitude).await.map_err(failed)
    }

    pub async fn reset_location(&mut self) -> Result<()> {
        let mut location = LocationSimulationClient::new(&mut self.server)
            .await
            .map_err(failed)?;

        location.clear().await.map_err(failed)
    }

    pub async fn processes(&mut self) -> Result<Vec<RunningProcess>> {
        let mut info = DeviceInfoClient::new(&mut self.server)
            .await
            .map_err(failed)?;

        info.running_processes().await.map_err(failed)
    }

    /// Starts the app afresh, ending it first if it runs.
    pub async fn launch(&mut self, bundle: &str) -> Result<u64> {
        let mut control = ProcessControlClient::new(&mut self.server)
            .await
            .map_err(failed)?;

        control
            .launch_app(bundle, None, None, false, true)
            .await
            .map_err(failed)
    }

    /// idevice's `kill_app` sends the pid as a bare number, which the phone
    /// ignores. pymobiledevice3 sends it archived, as Xcode does.
    pub async fn kill(&mut self, pid: u64) -> Result<()> {
        let mut control = self
            .server
            .make_channel("com.apple.instruments.server.services.processcontrol")
            .await
            .map_err(failed)?;

        control
            .call_method(
                Some("killPid:"),
                Some(vec![AuxValue::archived_value(pid)]),
                false,
            )
            .await
            .map_err(failed)
    }
}
