use std::rc::Rc;

use android::apps::Package;
use async_trait::async_trait;
use ios::idevice::Idevice;
use ios::idevice::installation_proxy::InstallationProxyClient;
use ios::idevice::springboardservices::SpringBoardServicesClient;
use ios::input::Orientation;
use plist::{Dictionary, Value};

use super::Iphone;
use super::instruments::with;
use crate::views::apps::{Apps, Found, Labeler};

const PROXY: &str = "com.apple.mobile.installation_proxy";

/// Only what the view shows, since every app's whole record is large.
const ATTRIBUTES: [&str; 8] = [
    "ApplicationType",
    "CFBundleDisplayName",
    "CFBundleIdentifier",
    "CFBundleName",
    "CFBundleShortVersionString",
    "CFBundleVersion",
    "Path",
    "SBAppTags",
];

fn failed(error: impl std::fmt::Display) -> String {
    format!("apps failed: {error}")
}

pub(super) fn text<'a>(app: &'a Dictionary, key: &str) -> Option<&'a str> {
    app.get(key)?.as_string()
}

impl Iphone {
    /// Every app the phone has, each as a dictionary of [`ATTRIBUTES`].
    pub(super) async fn browse(&self) -> Result<Vec<Dictionary>, String> {
        let mut proxy = InstallationProxyClient::new(self.service(PROXY).await?);
        let options = Dictionary::from_iter([
            ("ApplicationType", Value::from("Any")),
            (
                "ReturnAttributes",
                Value::Array(ATTRIBUTES.map(Value::from).into()),
            ),
        ]);
        let command = Dictionary::from_iter([
            ("Command", Value::from("Browse")),
            ("ClientOptions", Value::Dictionary(options)),
        ]);

        send(&mut proxy.idevice, &command).await?;

        // idevice's own `browse` stops at an answer without a list, so an
        // error from the phone would read as a phone with no apps.
        let mut apps = Vec::new();

        loop {
            let mut answer = read(&mut proxy.idevice).await?;

            if let Some(error) = text(&answer, "Error") {
                return Err(failed(error));
            }

            if let Some(listed) = answer.remove("CurrentList").and_then(Value::into_array) {
                apps.extend(listed.into_iter().filter_map(Value::into_dictionary));
            }

            if text(&answer, "Status") == Some("Complete") {
                return Ok(apps);
            }
        }
    }
}

/// A plist as lockdown's services frame it: its length as 4 big-endian bytes,
/// then the plist itself. idevice keeps its own helpers for this private.
async fn send(idevice: &mut Idevice, message: &Dictionary) -> Result<(), String> {
    let mut body = Vec::new();

    plist::to_writer_xml(&mut body, message).map_err(failed)?;

    let length = u32::try_from(body.len()).map_err(failed)?;
    let mut framed = length.to_be_bytes().to_vec();

    framed.extend(body);
    idevice.send_raw(&framed).await.map_err(failed)
}

async fn read(idevice: &mut Idevice) -> Result<Dictionary, String> {
    let length = idevice.read_raw(4).await.map_err(failed)?;
    let length = u32::from_be_bytes(length.try_into().map_err(|_| failed("short read"))?);
    let body = idevice.read_raw(length as usize).await.map_err(failed)?;

    plist::from_bytes(&body).map_err(failed)
}

/// Apple's own hidden apps, such as the ones behind system sheets, are left
/// out. `running` holds the bundle paths of the apps that run.
fn package(app: &Dictionary, running: &[String]) -> Option<Package> {
    let hidden = app
        .get("SBAppTags")
        .and_then(Value::as_array)
        .is_some_and(|tags| tags.iter().any(|tag| tag.as_string() == Some("hidden")));

    if hidden {
        return None;
    }

    let path = text(app, "Path")?;

    Some(Package {
        id: text(app, "CFBundleIdentifier")?.to_owned(),
        path: path.to_owned(),
        // CFBundleVersion is often dotted, which counts as 0. A new build
        // still misses the label cache, since it is installed at a new path.
        version: text(app, "CFBundleVersion")
            .and_then(|version| version.parse().ok())
            .unwrap_or(0),
        system: text(app, "ApplicationType") != Some("User"),
        launchable: true,
        running: running.iter().any(|real| inside(real, path)),
    })
}

/// True if `real`, a running process's app as Instruments names it, is the
/// bundle at `path`. Either may carry `/private` in front of `/var`.
pub(super) fn inside(real: &str, path: &str) -> bool {
    let real = real.trim_start_matches("/private");
    let path = path.trim_start_matches("/private");

    real == path
        || real
            .strip_prefix(path)
            .is_some_and(|rest| rest.starts_with('/'))
}

#[async_trait(?Send)]
impl Apps for Iphone {
    async fn packages(&self) -> Result<Vec<Package>, String> {
        // The view keeps the last list when this fails, and says nothing.
        let apps = self.browse().await?;
        // Without Developer Mode nothing shows as running.
        let running: Vec<String> = with(self.link, &self.id, async |instruments| {
            instruments.processes().await
        })
        .await
        .map(|processes| {
            processes
                .into_iter()
                .filter(|process| process.is_application)
                .map(|process| process.real_app_name)
                .collect()
        })
        .unwrap_or_default();

        Ok(apps
            .iter()
            .filter_map(|app| package(app, &running))
            .collect())
    }

    async fn labels(&self) -> Result<Rc<dyn Labeler>, String> {
        Ok(Rc::new(self.clone()))
    }

    async fn open(&self, id: &str) -> Result<(), String> {
        with(self.link, &self.id, async |instruments| {
            instruments.launch(id).await
        })
        .await
        .map(drop)
    }

    async fn stop(&self, id: &str) -> Result<(), String> {
        let apps = self.browse().await?;
        let Some(path) = apps
            .iter()
            .find(|app| text(app, "CFBundleIdentifier") == Some(id))
            .and_then(|app| text(app, "Path"))
        else {
            return Err(failed(format!("{id} is not installed")));
        };

        with(self.link, &self.id, async |instruments| {
            let processes = instruments.processes().await?;
            let mut done = Ok(());

            for process in processes {
                if done.is_ok() && inside(&process.real_app_name, path) {
                    done = instruments.kill(u64::from(process.pid)).await;
                }
            }

            done
        })
        .await
    }

    async fn uninstall(&self, id: &str) -> Result<(), String> {
        InstallationProxyClient::new(self.service(PROXY).await?)
            .uninstall(id, None)
            .await
            .map_err(failed)
    }
}

#[async_trait(?Send)]
impl Labeler for Iphone {
    async fn apps(&self, ids: &[&str]) -> Result<Vec<Found>, String> {
        let apps = self.browse().await?;
        let mut springboard =
            SpringBoardServicesClient::new(self.service(Orientation::SERVICE).await?);
        let mut found = Vec::with_capacity(ids.len());

        for id in ids {
            let app = apps
                .iter()
                .find(|app| text(app, "CFBundleIdentifier") == Some(id));
            let named = |key| app.and_then(|app| text(app, key)).map(str::to_owned);
            let image = springboard
                .get_icon_pngdata((*id).to_owned())
                .await
                .map(Some)
                .map_err(|error| format!("icons failed: {error}"));

            found.push(Found {
                id: (*id).to_owned(),
                label: named("CFBundleDisplayName").or_else(|| named("CFBundleName")),
                version: named("CFBundleShortVersionString"),
                image,
            });
        }

        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_process_is_matched_to_its_bundle() {
        let path = "/private/var/containers/Bundle/Application/A1/Maps.app";

        assert!(inside(
            "/var/containers/Bundle/Application/A1/Maps.app",
            path
        ));
        assert!(inside(
            "/private/var/containers/Bundle/Application/A1/Maps.app/Maps",
            path
        ));
        assert!(!inside(
            "/private/var/containers/Bundle/Application/A1/Maps.appx",
            path
        ));
    }

    #[test]
    fn hidden_apps_are_left_out() {
        let app = |tags: Vec<Value>| {
            Dictionary::from_iter([
                ("CFBundleIdentifier", Value::from("com.example")),
                ("Path", Value::from("/Applications/Example.app")),
                ("ApplicationType", Value::from("System")),
                ("SBAppTags", Value::Array(tags)),
            ])
        };

        assert!(package(&app(vec![Value::from("hidden")]), &[]).is_none());

        let shown = package(&app(Vec::new()), &[]).unwrap();

        assert!(shown.system);
        assert!(!shown.running);
    }
}
