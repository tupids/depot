//! The settings of the server come from the `--config` files it is given, each over the one
//! before, then from the environment, and then from the flags.

use std::net::SocketAddr;
use std::path::PathBuf;

use ::config::{Environment, File, FileFormat};
use anyhow::Context;
use educe::Educe;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};

// The flags that settings come from. A flag goes over the same setting of a config file.
// This is a plain comment because clap shows a doc comment here as the description of the
// whole command.
#[derive(Clone, Debug, clap::Args, Serialize)]
pub struct Flags {
    /// A TOML file of settings, over the ones before. May be given again. Environment
    /// variables that start with `BRAWL_` go over the files, as in `BRAWL_SERVICE__DB__URL`
    /// for `service.db.url`.
    #[arg(long, value_name = "FILE", global = true)]
    #[serde(skip)]
    config: Vec<PathBuf>,

    #[command(flatten)]
    api: ApiFlags,
}

#[derive(Clone, Debug, clap::Args, Serialize)]
struct ApiFlags {
    /// The address the server listens on.
    #[arg(long, value_name = "ADDRESS", global = true)]
    #[serde(skip_serializing_if = "Option::is_none")]
    listen: Option<SocketAddr>,
}

fn merged(flags: &Flags, environment: Environment) -> anyhow::Result<::config::Config> {
    let mut sources = ::config::Config::builder();

    for file in &flags.config {
        sources = sources.add_source(File::from(file.as_path()).format(FileFormat::Toml));
    }

    Ok(sources
        .add_source(environment)
        .add_source(::config::Config::try_from(flags)?)
        .build()?)
}

fn environment() -> Environment {
    // Without `prefix_separator`, config-rs puts the `__` separator after the prefix too,
    // which makes the variables `BRAWL__LISTEN`.
    Environment::with_prefix("BRAWL")
        .prefix_separator("_")
        .separator("__")
}

/// Everything `serve` is set up with. A misspelled setting is refused, here and in every
/// table below, so it cannot be silently ignored.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub api: Listener,

    #[serde(default)]
    pub outgoing: Outgoing,

    pub service: Services,

    /// The address people open the panel at, as in `https://brawl.example.com`. The server
    /// is reached under the same address.
    pub public_url: String,

    pub forge: Forge,
}

impl Settings {
    pub fn read(flags: &Flags) -> anyhow::Result<Self> {
        merged(flags, environment())?
            .try_deserialize()
            .context("invalid settings")
    }
}

/// How the server listens, which is the `api` table of the settings.
#[derive(Clone, Debug, Deserialize, Educe)]
#[educe(Default)]
#[serde(default, deny_unknown_fields)]
pub struct Listener {
    #[educe(Default(expression = SocketAddr::from(([127, 0, 0, 1], 8080))))]
    pub listen: SocketAddr,

    /// False keeps every connection on HTTP/1.1.
    #[educe(Default = true)]
    pub http2: bool,

    /// Without it the server answers plain HTTP.
    pub tls: Option<Tls>,

    /// Addresses a page may connect from besides `public_url`, as in `http://127.0.0.1:8081`.
    pub allowed_origins: Vec<String>,
}

/// The certificate the server answers HTTPS with.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    /// The certificate and the chain behind it, as PEM.
    pub cert: OrPath<String>,

    /// The certificate's private key, as PEM.
    pub key: OrPath<SecretString>,

    /// CA certificates as PEM. With any, a client has to show a certificate one of them
    /// issued, or its connection is refused.
    #[serde(default)]
    pub client_ca: Vec<OrPath<String>>,
}

/// The connections the server makes to GitHub, which is the `outgoing` table of the settings.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outgoing {
    #[serde(default)]
    pub tls: OutgoingTls,
}

#[derive(Clone, Debug, Deserialize, Educe)]
#[educe(Default)]
#[serde(default, deny_unknown_fields)]
pub struct OutgoingTls {
    /// CA certificates as PEM, trusted on top of the ones the machine trusts.
    pub roots: Vec<OrPath<String>>,

    /// False leaves out the CA certificates the machine trusts, so `roots` alone are trusted.
    #[educe(Default = true)]
    pub system_roots: bool,
}

/// A setting written in place, as in `cert = "..."`, or the path of a file that holds it, as
/// in `cert.path = "..."`.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum OrPath<T> {
    Path { path: PathBuf },
    Inline(T),
}

impl<T: Clone + From<String>> OrPath<T> {
    pub fn read(&self) -> anyhow::Result<T> {
        match self {
            OrPath::Path { path } => std::fs::read_to_string(path)
                .map(T::from)
                .with_context(|| format!("cannot read {}", path.display())),
            OrPath::Inline(value) => Ok(value.clone()),
        }
    }
}

/// The services the server keeps its data in, which is the `service` table of the settings.
/// `serve` and `migrate` read the same settings, so a migration reaches exactly the services
/// the server runs against.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Services {
    pub db: Database,

    #[serde(default)]
    pub events: EventsService,
}

impl Services {
    /// `migrate` needs the services alone, so this asks for no other setting.
    pub fn read(flags: &Flags) -> anyhow::Result<Self> {
        merged(flags, environment())?
            .get("service")
            .context("invalid settings")
    }
}

/// The primary database.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Database {
    /// As in `postgresql://brawl@localhost/brawl`. A URL can hold a password.
    pub url: SecretString,
}

/// The backend topics and queues are kept in, picked by the name of its table, as in
/// `[service.events.db]`.
#[derive(Clone, Debug, Deserialize, Educe)]
#[educe(Default)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum EventsService {
    /// A database. The primary database is used without `url`.
    #[educe(Default)]
    Db { url: Option<SecretString> },
}

/// The settings a running server keeps at hand.
#[derive(Clone, Debug)]
pub struct Config {
    pub public_url: String,
    pub allowed_origins: Vec<String>,
    pub forge: Forge,
}

/// Where repositories come from and people sign in, picked by the name of its table, as in
/// `[forge.github]`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Forge {
    Github(GithubApp),
}

impl Forge {
    // shortcut: GitHub is the only forge, so the code asks for its settings outright. A second
    // forge needs each caller of this to choose by forge instead.
    pub fn github(&self) -> &GithubApp {
        let Forge::Github(github) = self;

        github
    }
}

/// The GitHub App the server acts as.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GithubApp {
    pub webhook_secret: SecretString,

    pub client_id: String,

    pub client_secret: SecretString,

    /// The address of GitHub, for a GitHub Enterprise Server.
    #[serde(default = "default_github_url")]
    pub url: String,

    /// The address of the API of GitHub, for a GitHub Enterprise Server.
    #[serde(default = "default_github_api_url")]
    pub api_url: String,
}

fn default_github_url() -> String {
    "https://github.com".to_owned()
}

fn default_github_api_url() -> String {
    "https://api.github.com".to_owned()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;

    use secrecy::ExposeSecret;

    use super::*;

    #[derive(clap::Parser)]
    struct Cli {
        #[command(flatten)]
        flags: Flags,
    }

    fn flags(args: &[&str]) -> Flags {
        let name = std::iter::once("brawl-server");

        <Cli as clap::Parser>::parse_from(name.chain(args.iter().copied())).flags
    }

    fn variables(variables: &[(&str, &str)]) -> Environment {
        let variables: HashMap<String, String> = variables
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();

        environment().source(Some(variables))
    }

    #[test]
    fn flags_go_over_the_environment_over_files() {
        let folder = tempfile::tempdir().unwrap();
        let defaults = folder.path().join("defaults.toml");
        let config = folder.path().join("config.toml");
        std::fs::write(
            &defaults,
            r#"
            public_url = "https://defaults.example.com"

            [api]
            listen = "127.0.0.1:1"

            [api.tls]
            cert.path = "cert.pem"
            key = "inline key"

            [forge.github]
            webhook_secret = "secret"
            client_id = "id"
            client_secret = "client secret"

            [service.db]
            url = "postgresql://brawl@localhost/brawl"

            [service.events.db]

            [outgoing.tls]
            roots = [{ path = "roots.pem" }, "inline root"]
            "#,
        )
        .unwrap();
        std::fs::write(&config, r#"public_url = "https://brawl.example.com""#).unwrap();
        let flags = flags(&[
            "--config",
            defaults.to_str().unwrap(),
            "--config",
            config.to_str().unwrap(),
            "--listen",
            "0.0.0.0:80",
        ]);
        let environment = variables(&[
            ("BRAWL_API__LISTEN", "127.0.0.1:2"),
            ("BRAWL_SERVICE__EVENTS__DB__URL", "sqlite:events.db"),
        ]);
        let settings: Settings = merged(&flags, environment)
            .unwrap()
            .try_deserialize()
            .unwrap();
        let EventsService::Db { url } = settings.service.events;
        let tls = settings.api.tls.unwrap();

        assert_eq!(settings.public_url, "https://brawl.example.com");
        assert_eq!(settings.api.listen, "0.0.0.0:80".parse().unwrap());
        assert!(settings.api.http2);
        assert!(matches!(tls.cert, OrPath::Path { path } if path == Path::new("cert.pem")));
        assert!(matches!(tls.key, OrPath::Inline(key) if key.expose_secret() == "inline key"));
        assert!(matches!(
            &settings.outgoing.tls.roots[..],
            [OrPath::Path { path }, OrPath::Inline(root)]
                if path == Path::new("roots.pem") && root == "inline root"
        ));
        assert!(tls.client_ca.is_empty());
        assert!(settings.outgoing.tls.system_roots);
        assert_eq!(
            settings.service.db.url.expose_secret(),
            "postgresql://brawl@localhost/brawl"
        );
        assert_eq!(url.unwrap().expose_secret(), "sqlite:events.db");
        assert_eq!(settings.forge.github().url, "https://github.com");
    }

    #[test]
    fn migrate_reads_the_services_alone() {
        let environment = variables(&[("BRAWL_SERVICE__DB__URL", "sqlite::memory:")]);
        let services: Services = merged(&flags(&[]), environment)
            .unwrap()
            .get("service")
            .unwrap();
        let EventsService::Db { url } = services.events;

        assert_eq!(services.db.url.expose_secret(), "sqlite::memory:");
        assert!(url.is_none());
    }

    #[test]
    fn a_misspelled_setting_is_refused() {
        let right = [
            ("BRAWL_SERVICE__DB__URL", "sqlite::memory:"),
            ("BRAWL_PUBLIC_URL", "https://brawl.example.com"),
            ("BRAWL_FORGE__GITHUB__WEBHOOK_SECRET", "secret"),
            ("BRAWL_FORGE__GITHUB__CLIENT_ID", "id"),
            ("BRAWL_FORGE__GITHUB__CLIENT_SECRET", "client secret"),
        ];
        let read = |wrong: &[(&str, &str)]| {
            merged(&flags(&[]), variables(&[&right[..], wrong].concat()))
                .unwrap()
                .try_deserialize::<Settings>()
        };

        assert!(read(&[]).is_ok());
        assert!(read(&[("BRAWL_OUTGOIN__TLS__ROOTS", "roots")]).is_err());
        assert!(read(&[("BRAWL_SERVICE__DB__ULR", "sqlite::memory:")]).is_err());
    }

    #[test]
    fn a_setting_is_read_in_place_or_from_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("cert.pem");
        std::fs::write(&path, "from a file").unwrap();
        let file = OrPath::<String>::Path { path };
        let gone = OrPath::<String>::Path {
            path: folder.path().join("gone.pem"),
        };

        assert_eq!(file.read().unwrap(), "from a file");
        assert_eq!(
            OrPath::Inline("in place".to_owned()).read().unwrap(),
            "in place"
        );
        assert!(gone.read().is_err());
    }
}
