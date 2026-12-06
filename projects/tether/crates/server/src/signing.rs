//! tetherd's Apple account, which signs apps for iPhones (isideload).
//! The folder keeps the session, the picked team and this machine's anisette
//! provisioning, which the anisette server is sent with each request but does
//! not keep. The password is dropped once its sign-in ends.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail, ensure};
use isideload::anisette::AnisetteDataGenerator;
use isideload::anisette::remote_v3::{DEFAULT_ANISETTE_V3_URL, RemoteV3AnisetteProvider};
use isideload::auth::apple_account::{
    AppleAccount, TrustedNumber, TwoFactorCallbackParams, TwoFactorCallbackResponse,
};
use isideload::dev::developer_session::{DeveloperSession, TeamsApi};
use isideload::util::fs_storage::FsStorage;
use protocol::{Phone, Team, Topic, Value};
use rootcause::Report;
use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, oneshot};
use tokio::task::AbortHandle;

use crate::topics::Topics;

const SESSION: &str = "session.plist";
const TEAM: &str = "team";

/// What restores a sign-in without the password. `spd` is the account's
/// tokens as GrandSlam sent them, which is all isideload reads to sign.
#[derive(Serialize, Deserialize)]
struct Session {
    email: String,
    spd: plist::Dictionary,
}

pub(crate) struct Signing {
    folder: PathBuf,
    /// The anisette v3 server's URL.
    anisette: String,
    topics: Arc<Topics>,
    state: Mutex<protocol::Signing>,
    /// Answers the two-factor prompt of the sign-in that waits for one.
    answer: Mutex<Option<oneshot::Sender<TwoFactorCallbackResponse>>>,
    /// The sign-in or restore under way, which signing out stops.
    running: Mutex<Option<AbortHandle>>,
    account: tokio::sync::Mutex<Option<AppleAccount>>,
}

impl Signing {
    /// Restores a kept session in the background, which asks Apple for the
    /// account's teams.
    pub(crate) fn new(folder: PathBuf, anisette: Option<String>, topics: Arc<Topics>) -> Arc<Self> {
        let kept = std::fs::read(folder.join(SESSION))
            .ok()
            .and_then(|bytes| plist::from_bytes::<Session>(&bytes).ok());
        let state = match &kept {
            Some(session) => protocol::Signing::SigningIn {
                email: session.email.clone(),
            },
            None => protocol::Signing::SignedOut { error: None },
        };
        let signing = Arc::new(Self {
            folder,
            anisette: anisette.unwrap_or_else(|| DEFAULT_ANISETTE_V3_URL.to_owned()),
            topics,
            state: Mutex::new(state),
            answer: Mutex::default(),
            running: Mutex::default(),
            account: tokio::sync::Mutex::default(),
        });

        if let Some(session) = kept {
            let restoring = signing.clone();

            signing.run(async move {
                let provider = restoring.anisette()?;
                let generator = AnisetteDataGenerator::new(Arc::new(RwLock::new(provider)));
                let mut account = AppleAccount::new(&session.email, generator, false, None, Some(10))
                    .await
                    .map_err(apple)?;

                account.spd = Some(session.spd);
                restoring.signed_in(account).await
            });
        }

        signing
    }

    pub(crate) fn state(&self) -> protocol::Signing {
        self.state.lock().unwrap().clone()
    }

    fn set(&self, state: protocol::Signing) {
        *self.state.lock().unwrap() = state.clone();
        self.topics.value(&Topic::Signing, Value::Signing(state));
    }

    /// Runs a sign-in or restore, and shows its failure as signed out. A kept
    /// session stays, so a restore that failed for the network tries again at
    /// the next start, and the next sign-in replaces an expired one.
    fn run(self: &Arc<Self>, work: impl Future<Output = Result<()>> + Send + 'static) {
        let signing = self.clone();
        let task = tokio::spawn(async move {
            let Err(error) = work.await else {
                return;
            };

            tracing::warn!("apple sign-in failed: {error:#}");
            signing.answer.lock().unwrap().take();
            signing.set(protocol::Signing::SignedOut {
                error: Some(format!("{error:#}")),
            });
        });

        if let Some(earlier) = self.running.lock().unwrap().replace(task.abort_handle()) {
            earlier.abort();
        }
    }

    pub(crate) fn sign_in(self: &Arc<Self>, email: &str, password: &str) -> Result<String> {
        let email = email.trim().to_owned();

        ensure!(!email.is_empty(), "Apple ID is required");
        ensure!(!password.is_empty(), "password is required");
        ensure!(
            matches!(
                self.state(),
                protocol::Signing::SignedOut { .. } | protocol::Signing::SignedIn { .. }
            ),
            "already signing in"
        );

        self.set(protocol::Signing::SigningIn {
            email: email.clone(),
        });

        let signing = self.clone();
        let password = password.to_owned();

        self.run(async move {
            let provider = signing.anisette()?;
            let asking = signing.clone();
            let account = AppleAccount::builder(&email)
                .anisette_provider(provider)
                .login(&password, move |params| {
                    let asking = asking.clone();

                    async move {
                        asking
                            .ask(params)
                            .await
                            .map_err(|error| rootcause::report!("{error:#}"))
                    }
                })
                .await
                .map_err(apple)?;

            drop(password);
            signing.signed_in(account).await
        });

        Ok("Signing in to Apple".to_owned())
    }

    /// Shows Apple's two-factor prompt, and waits for the page's answer.
    async fn ask(&self, params: TwoFactorCallbackParams) -> Result<TwoFactorCallbackResponse> {
        let (answer, answered) = oneshot::channel();
        let email = match self.state() {
            protocol::Signing::SigningIn { email } | protocol::Signing::Code { email, .. } => email,
            _ => bail!("sign-in stopped"),
        };
        let texted = params
            .sms
            .then(|| {
                params
                    .numbers
                    .iter()
                    .find(|number| Some(number.id) == params.selected_number_id)
            })
            .flatten()
            .map(phone);

        *self.answer.lock().unwrap() = Some(answer);
        self.set(protocol::Signing::Code {
            email,
            pending: !params.unknown,
            texted,
            phones: params.numbers.iter().map(phone).collect(),
            error: params.last_error,
        });

        answered.await.context("sign-in stopped")
    }

    fn reply(&self, response: TwoFactorCallbackResponse) -> Result<()> {
        let answer = self
            .answer
            .lock()
            .unwrap()
            .take()
            .context("Apple has not asked for a code")?;

        if let protocol::Signing::Code { email, .. } = self.state() {
            self.set(protocol::Signing::SigningIn { email });
        }

        answer
            .send(response)
            .map_err(|_| anyhow::anyhow!("sign-in stopped"))
    }

    pub(crate) fn code(&self, code: &str) -> Result<String> {
        let code = code.trim();

        ensure!(!code.is_empty(), "code is required");

        self.reply(TwoFactorCallbackResponse::SubmitCode(code.to_owned()))?;

        Ok("Checking the code".to_owned())
    }

    pub(crate) fn resend(&self, phone: Option<u32>) -> Result<String> {
        self.reply(match phone {
            Some(phone) => TwoFactorCallbackResponse::SendSms(phone),
            None => TwoFactorCallbackResponse::SendToDevices,
        })?;

        Ok("Asked Apple for a new code".to_owned())
    }

    pub(crate) async fn pick_team(&self, team: &str) -> Result<String> {
        let protocol::Signing::SignedIn { email, teams, .. } = self.state() else {
            bail!("not signed in to Apple");
        };
        let picked = teams
            .iter()
            .find(|known| known.id == team)
            .context("team not found")?
            .name
            .clone();

        write_private(&self.folder.join(TEAM), team.as_bytes())?;
        self.set(protocol::Signing::SignedIn {
            email,
            teams,
            team: Some(team.to_owned()),
        });

        Ok(format!("Signing as {picked}"))
    }

    pub(crate) async fn sign_out(&self) -> Result<String> {
        if let Some(running) = self.running.lock().unwrap().take() {
            running.abort();
        }

        self.answer.lock().unwrap().take();
        *self.account.lock().await = None;

        for file in [SESSION, TEAM] {
            match std::fs::remove_file(self.folder.join(file)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error).context("sign-out failed");
                }
                _ => {}
            }
        }

        self.set(protocol::Signing::SignedOut { error: None });

        Ok("Signed out of Apple".to_owned())
    }

    /// Keeps the session and lists the account's teams. One team is picked
    /// by itself, and an earlier pick is kept while the account still has it.
    async fn signed_in(&self, mut account: AppleAccount) -> Result<()> {
        let mut developer = DeveloperSession::from_account(&mut account)
            .await
            .map_err(apple)?;
        let teams: Vec<Team> = developer
            .list_teams()
            .await
            .map_err(apple)?
            .into_iter()
            .map(|team| Team {
                name: team.name.unwrap_or_else(|| team.team_id.clone()),
                id: team.team_id,
            })
            .collect();
        let kept = std::fs::read_to_string(self.folder.join(TEAM)).ok();
        let team = match teams.as_slice() {
            [only] => Some(only.id.clone()),
            _ => kept.filter(|kept| teams.iter().any(|team| team.id == *kept)),
        };

        let email = account.email.clone();
        let session = Session {
            email: email.clone(),
            spd: account.spd.clone().context("Apple sent no session")?,
        };
        let mut bytes = Vec::new();

        plist::to_writer_xml(&mut bytes, &session)?;
        write_private(&self.folder.join(SESSION), &bytes)?;

        *self.account.lock().await = Some(account);
        self.set(protocol::Signing::SignedIn { email, teams, team });

        Ok(())
    }

    /// The serial is the one isideload uses, which Apple shows in the
    /// account's device list.
    fn anisette(&self) -> Result<RemoteV3AnisetteProvider> {
        let storage = FsStorage::new(self.folder.join("anisette"));

        RemoteV3AnisetteProvider::new(&self.anisette, Box::new(storage), "0".to_owned())
            .map_err(apple)
    }
}

/// isideload's errors are rootcause reports, which anyhow cannot hold.
fn apple(error: Report) -> anyhow::Error {
    anyhow!("{error}")
}

fn phone(number: &TrustedNumber) -> Phone {
    Phone {
        id: number.id,
        number: number.number_with_dial_code.clone(),
    }
}

/// The session's tokens sign in as the account, so only tetherd's user can
/// read the file.
fn write_private(file: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }

    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(file)
        .with_context(|| file.display().to_string())?
        .write_all(bytes)?;

    Ok(())
}
