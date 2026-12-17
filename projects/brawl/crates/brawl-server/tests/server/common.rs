//! What the tests share: a brawl server on each kind of database, a small server that stands
//! in for GitHub, and a panel that connects as the real one does.

use std::future::Future;
use std::net::SocketAddr;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State as Extract;
use axum::http::{Method, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use brawl_server::{
    Config, Database, EventsService, Forge, GithubApp, Listener, OpenedEvents, OrPath, Outgoing,
    Services, State, Timing, Tls, router, work,
};
use brawl_server_api::{Api, Repositories, Repository, RepositoryId, Watch, Watchable};
use brawl_server_db::DatabaseConnection;
use brawl_server_events_db::entity::job;
use brawl_server_schema::migrate;
use bytes::Bytes;
use futures::{SinkExt, StreamExt, future};
use hmac::{Hmac, KeyInit, Mac};
use hyper::client::conn::http2;
use hyper::ext::Protocol;
use hyper_util::rt::{TokioExecutor, TokioIo};
use remoc::RemoteSend;
use remoc::prelude::*;
use rustls::pki_types::{PrivatePkcs8KeyDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use sea_orm::EntityTrait;
use serde_json::{Value, json};
use sha2::Sha256;
use tempfile::TempDir;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::Role;

pub(crate) const PUSH: &str = include_str!("../fixtures/push_webhook_event.json");
pub(crate) const PULL_REQUEST_OPENED: &str =
    include_str!("../fixtures/pull_request_opened_webhook_event.json");
pub(crate) const PULL_REQUEST_CLOSED: &str =
    include_str!("../fixtures/pull_request_closed_webhook_event.json");
pub(crate) const INSTALLATION_CREATED: &str =
    include_str!("../fixtures/installation_created_webhook_event.json");
pub(crate) const INSTALLATION_DELETED: &str =
    include_str!("../fixtures/installation_deleted_webhook_event.json");
pub(crate) const REPOSITORIES_REMOVED: &str =
    include_str!("../fixtures/installation_repositories_removed_webhook_event.json");
pub(crate) const REPOSITORY_DELETED: &str =
    include_str!("../fixtures/repository_deleted_webhook_event.json");

pub(crate) const SECRET: &str = "webhook secret";
pub(crate) const PANEL: &str = "http://panel.test";

/// An address the settings also let a page connect from.
pub(crate) const ALLOWED: &str = "http://allowed.test";

/// The GitHub id of `gagbo/Sizr`, the private repository in `INSTALLATION_CREATED`.
pub(crate) const PRIVATE: u64 = 51965720;

pub(crate) const PATIENCE: Duration = Duration::from_secs(20);

/// The cookie a signed-in browser holds.
pub(crate) const SESSION: &str = "__Host-brawl-session";

/// A database server of its own for one test, which stops when this is dropped.
pub(crate) struct Server {
    server: Child,
    url: String,
    _folder: tempfile::TempDir,
}

/// The port is free now, and nothing else is likely to take it before the server does.
pub(crate) fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

impl Server {
    pub(crate) fn postgres() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let made = Command::new("initdb")
            .arg("--pgdata")
            .arg(folder.path())
            .args(["--username", "brawl", "--auth", "trust", "--no-sync"])
            .stdout(Stdio::null())
            .status()
            .expect("the `postgresql` feature is on, so its tests need `initdb` and `postgres`");
        assert!(made.success());

        let port = free_port();
        let server = Command::new("postgres")
            .arg("-D")
            .arg(folder.path())
            .args(["-p", &port.to_string()])
            .args(["-c", "listen_addresses=127.0.0.1"])
            .args(["-c", "unix_socket_directories="])
            .args(["-c", "fsync=off"])
            .stderr(Stdio::null())
            .spawn()
            .unwrap();

        Server {
            server,
            url: format!("postgresql://brawl@127.0.0.1:{port}/postgres"),
            _folder: folder,
        }
    }

    pub(crate) fn mysql() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let data = folder.path().join("data");
        let made = Command::new("mysqld")
            .arg("--no-defaults")
            .arg("--initialize-insecure")
            .arg(format!("--datadir={}", data.display()))
            .stderr(Stdio::null())
            .status()
            .expect("the `mysql` feature is on, so its tests need `mysqld`");
        assert!(made.success());

        let init = folder.path().join("init.sql");
        std::fs::write(&init, "CREATE DATABASE brawl;").unwrap();

        let port = free_port();
        let server = Command::new("mysqld")
            .arg("--no-defaults")
            .arg(format!("--datadir={}", data.display()))
            .arg(format!("--init-file={}", init.display()))
            .arg(format!(
                "--socket={}",
                folder.path().join("socket").display()
            ))
            .arg(format!("--port={port}"))
            .args(["--bind-address=127.0.0.1", "--mysqlx=OFF", "--skip-log-bin"])
            .stderr(Stdio::null())
            .spawn()
            .unwrap();

        Server {
            server,
            url: format!("mysql://root@127.0.0.1:{port}/brawl"),
            _folder: folder,
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // The folder goes with it, so the server has nothing to save by stopping slowly.
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

/// The repositories the stand-in for GitHub says the signed-in user can reach, as GitHub ids.
#[derive(Default)]
pub(crate) struct Github {
    pub(crate) reachable: Mutex<Vec<u64>>,
}

fn github(github: Arc<Github>) -> Router {
    let user = serde_json::from_str::<Value>(PUSH).unwrap()["sender"].clone();
    Router::new()
        .route(
            "/login/oauth/access_token",
            post(|| async { Json(json!({ "access_token": "a token", "token_type": "bearer" })) }),
        )
        .route("/user", get(move || async move { Json(user) }))
        .route(
            "/user/installations",
            get(|| async { Json(json!({ "installations": [{ "id": 1 }] })) }),
        )
        .route(
            "/user/installations/1/repositories",
            get(|Extract(github): Extract<Arc<Github>>| async move {
                let repositories: Vec<Value> = github
                    .reachable
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|id| json!({ "id": id, "permissions": { "pull": true } }))
                    .collect();

                Json(json!({ "repositories": repositories }))
            }),
        )
        .with_state(github)
}

/// Serves `router` on a port of its own, the way `brawl-server serve` listens.
async fn listen(router: Router, settings: Listener) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        brawl_server::serve(listener, &settings, router)
            .await
            .unwrap()
    });

    address
}

/// A certificate made for one test, and its key.
pub(crate) type Certified = rcgen::CertifiedKey<rcgen::KeyPair>;

pub(crate) fn certified() -> Certified {
    rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap()
}

/// What a listener reads to answer HTTPS as `server`. With `client`, that certificate is the
/// only one it lets in. The key is given as a file, which lasts as long as the folder that is
/// returned, and the rest in place, so a test covers both ways to write a setting.
pub(crate) fn tls_files(server: &Certified, client: Option<&Certified>) -> (Tls, TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let key = folder.path().join("key.pem");
    std::fs::write(&key, server.signing_key.serialize_pem()).unwrap();
    let tls = Tls {
        cert: OrPath::Inline(server.cert.pem()),
        key: OrPath::Path { path: key },
        client_ca: Vec::from_iter(client.map(|client| OrPath::Inline(client.cert.pem()))),
    };

    (tls, folder)
}

/// Opens a TLS connection as a client that trusts `server`, shows `client` as its own
/// certificate and offers `protocol` alone.
pub(crate) async fn tls_stream(
    address: SocketAddr,
    server: &Certified,
    client: Option<&Certified>,
    protocol: &[u8],
) -> std::io::Result<TlsStream<TcpStream>> {
    let mut roots = RootCertStore::empty();
    roots.add(server.cert.der().clone()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots);
    let mut config = match client {
        Some(client) => {
            let key = PrivatePkcs8KeyDer::from(client.signing_key.serialize_der());

            config
                .with_client_auth_cert(vec![client.cert.der().clone()], key.into())
                .unwrap()
        }
        None => config.with_no_client_auth(),
    };
    config.alpn_protocols = vec![protocol.to_vec()];
    let stream = TcpStream::connect(address).await?;

    TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("localhost").unwrap(), stream)
        .await
}

/// True if the server turned the connection away, in the handshake or right after it. An
/// HTTP/2 server that lets a client in speaks first, so a read tells the two apart.
pub(crate) async fn turned_away(connected: std::io::Result<TlsStream<TcpStream>>) -> bool {
    let Ok(mut stream) = connected else {
        return true;
    };

    matches!(stream.read(&mut [0]).await, Err(_) | Ok(0))
}

/// One brawl with one copy of the server, and what the copies of it share.
pub(crate) struct Brawl {
    pub(crate) services: Services,
    pub(crate) config: Config,
    pub(crate) github: Arc<Github>,
    pub(crate) db: DatabaseConnection,
    pub(crate) events_db: DatabaseConnection,
    pub(crate) address: SocketAddr,
    pub(crate) http: reqwest::Client,
    outgoing: Outgoing,
    state: Arc<State>,
    _files: Option<TempDir>,
    pub(crate) _server: Option<Server>,
}

impl Brawl {
    pub(crate) async fn sqlite() -> Self {
        Brawl::start(None, false).await
    }

    /// On SQLite, with a GitHub that answers HTTPS under a certificate no machine trusts. The
    /// server is told to trust it in its settings.
    pub(crate) async fn sqlite_with_github_over_tls() -> Self {
        Brawl::start(None, true).await
    }

    pub(crate) async fn postgresql() -> Self {
        Brawl::start(Some(Server::postgres()), false).await
    }

    pub(crate) async fn mysql() -> Self {
        Brawl::start(Some(Server::mysql()), false).await
    }

    async fn start(server: Option<Server>, github_over_tls: bool) -> Self {
        // A failing test then shows what the server logged.
        let _ = tracing_subscriber::fmt().with_test_writer().try_init();

        let url = match &server {
            Some(server) => server.url.clone(),
            None => "sqlite::memory:".to_owned(),
        };
        let services = Services {
            db: Database { url: url.into() },
            events: EventsService::default(),
        };

        // A database server takes connections a moment after its process has started.
        let mut opened = eventually(|| async {
            let mut opened = services.open().await.ok()?;
            migrate(&mut opened.db.schema).await.ok()?;

            Some(opened)
        })
        .await;
        migrate(&mut opened.events).await.unwrap();

        let OpenedEvents::Db(events_db) = &opened.events;
        let events_db = events_db.connection.clone();
        let github = Arc::new(Github::default());
        let stand_in = self::github(github.clone());
        let mut outgoing = Outgoing::default();
        let mut files = None;
        let github_url = if github_over_tls {
            let (tls, folder) = tls_files(&certified(), None);
            outgoing.tls.roots = vec![tls.cert.clone()];
            files = Some(folder);
            let settings = Listener {
                tls: Some(tls),
                ..Listener::default()
            };

            format!(
                "https://localhost:{}",
                listen(stand_in, settings).await.port()
            )
        } else {
            format!("http://{}", listen(stand_in, Listener::default()).await)
        };
        let config = Config {
            public_url: PANEL.to_owned(),
            allowed_origins: vec![ALLOWED.to_owned()],
            forge: Forge::Github(GithubApp {
                webhook_secret: SECRET.into(),
                client_id: "client".to_owned(),
                client_secret: "client secret".into(),
                url: github_url.clone(),
                api_url: github_url,
            }),
        };
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let db = opened.db.connection.clone();
        let state = copy(&config, &outgoing, db, &opened.events).await;
        let address = listen(router(state.clone()), Listener::default()).await;

        Brawl {
            services,
            config,
            github,
            db: opened.db.connection,
            events_db,
            address,
            http,
            outgoing,
            state,
            _files: files,
            _server: server,
        }
    }

    /// Starts another copy of the server on the same services.
    pub(crate) async fn another_copy(&self) -> SocketAddr {
        let opened = self.services.open().await.unwrap();
        let db = opened.db.connection;
        let state = copy(&self.config, &self.outgoing, db, &opened.events).await;

        listen(router(state), Listener::default()).await
    }

    /// Serves this copy on one more port, as `settings` say.
    pub(crate) async fn listen(&self, settings: Listener) -> SocketAddr {
        listen(router(self.state.clone()), settings).await
    }

    pub(crate) async fn deliver(&self, kind: &str, id: &str, body: &str) -> u16 {
        let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
        mac.update(body.as_bytes());
        let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));

        self.post(kind, id, body, &signature).await
    }

    pub(crate) async fn post(&self, kind: &str, id: &str, body: &str, signature: &str) -> u16 {
        self.http
            .post(format!("http://{}/forge/github/webhook", self.address))
            .header("x-github-event", kind)
            .header("x-github-delivery", id)
            .header("x-hub-signature-256", signature)
            .body(body.to_owned())
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    /// Delivers a webhook and waits until a server has applied it.
    pub(crate) async fn apply(&self, kind: &str, id: &str, body: &str) {
        assert_eq!(self.deliver(kind, id, body).await, 202);
        self.settled().await;
    }

    /// Waits until every delivery that was taken in has been applied.
    pub(crate) async fn settled(&self) {
        eventually(|| {
            let db = self.events_db.clone();
            async move {
                let left = job::Entity::find().all(&db).await.unwrap();

                left.is_empty().then_some(())
            }
        })
        .await;
    }

    /// Signs in through the callback GitHub sends a browser to, and returns the session.
    pub(crate) async fn sign_in(&self) -> String {
        let response = self
            .http
            .get(format!(
                "http://{}/auth/github/callback?code=a-code&state=expected",
                self.address
            ))
            .header("cookie", "__Host-brawl-oauth-state=expected")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 303);

        let prefix = format!("{}=", SESSION);
        let cookie = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|cookie| cookie.to_str().unwrap())
            .find(|cookie| cookie.starts_with(&prefix))
            .unwrap();
        assert!(cookie.contains("HttpOnly") && cookie.contains("Secure"));

        cookie[prefix.len()..cookie.find(';').unwrap()].to_owned()
    }

    pub(crate) async fn connect(&self, session: Option<&str>) -> Api {
        connect(self.address, session).await
    }
}

pub(crate) async fn copy(
    config: &Config,
    outgoing: &Outgoing,
    db: DatabaseConnection,
    events: &OpenedEvents,
) -> Arc<State> {
    // GitHub is asked on every call, so a test sees a change of access at once, and no test
    // waits a minute for a watch to end.
    let timing = Timing {
        events_refresh: Duration::from_millis(10),
        access_age: Duration::ZERO,
        recheck: Duration::from_millis(50),
    };
    let events = events.start(&timing).await.unwrap();
    let state = State::new(config.clone(), outgoing, db, events, 1, timing).unwrap();
    tokio::spawn(work(state.clone()));

    state
}

pub(crate) fn request(
    address: SocketAddr,
    origin: Option<&str>,
    session: Option<&str>,
) -> axum::http::Request<()> {
    let mut request = format!("ws://{address}/api").into_client_request().unwrap();
    if let Some(origin) = origin {
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
    }

    if let Some(session) = session {
        let cookie = format!("{}={session}", SESSION);
        request
            .headers_mut()
            .insert("cookie", cookie.parse().unwrap());
    }

    request
}

/// Connects as the panel does: a WebSocket from the panel's origin, with remoc over it.
pub(crate) async fn connect(address: SocketAddr, session: Option<&str>) -> Api {
    let (socket, _) = tokio_tungstenite::connect_async(request(address, Some(PANEL), session))
        .await
        .unwrap();

    panel(socket).await
}

/// Connects as `connect` does, with the WebSocket opened by HTTP/2's extended CONNECT
/// (RFC 8441), as a proxy that speaks HTTP/2 to the server opens it.
pub(crate) async fn connect_http2(address: SocketAddr) -> Api {
    let stream = TcpStream::connect(address).await.unwrap();

    over_http2(stream, format!("http://{address}/api")).await
}

/// Opens the WebSocket at `uri` with an extended CONNECT on an HTTP/2 connection over
/// `stream`.
pub(crate) async fn over_http2<S>(stream: S, uri: String) -> Api
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, connection) = http2::Builder::new(TokioExecutor::new())
        .handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection);

    // The server's SETTINGS frame is what allows an extended CONNECT, and the client refuses
    // to send one before that frame arrives.
    let mut response = eventually(|| {
        let request = axum::http::Request::builder()
            .method(Method::CONNECT)
            .extension(Protocol::from_static("websocket"))
            .uri(&uri)
            .header("sec-websocket-version", "13")
            .header("origin", PANEL)
            .body(Body::empty())
            .unwrap();
        let sent = sender.send_request(request);

        async { sent.await.ok() }
    })
    .await;
    assert_eq!(response.status(), StatusCode::OK);

    let upgraded = TokioIo::new(hyper::upgrade::on(&mut response).await.unwrap());

    panel(WebSocketStream::from_raw_socket(upgraded, Role::Client, None).await).await
}

/// Runs remoc over an open WebSocket and takes the API the server sends down it.
pub(crate) async fn panel<S>(socket: WebSocketStream<S>) -> Api
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (socket_tx, socket_rx) = socket.split();
    let transport_tx = socket_tx.with(|packet: Bytes| {
        future::ready(Ok::<_, tokio_tungstenite::tungstenite::Error>(
            Message::Binary(packet),
        ))
    });
    let transport_rx = socket_rx.filter_map(|message| {
        future::ready(match message {
            Ok(Message::Binary(packet)) => Some(Ok(packet)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        })
    });

    remoc::Connect::framed(
        remoc::Cfg::default(),
        Box::pin(transport_tx),
        Box::pin(transport_rx),
    )
    .consume()
    .await
    .unwrap()
}

/// Tries `attempt` until it gives a value.
pub(crate) async fn eventually<T, F, Fut>(mut attempt: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    let tries = async {
        loop {
            if let Some(value) = attempt().await {
                return value;
            }

            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };

    tokio::time::timeout(PATIENCE, tries)
        .await
        .expect("it never happened")
}

/// Applies the changes of `watch` until `done` holds for its state.
pub(crate) async fn until<T>(watch: &mut Watch<T>, done: impl Fn(&T) -> bool)
where
    T: Watchable<Change: RemoteSend>,
{
    let changes = async {
        while !done(&watch.state) {
            assert!(watch.changed().await, "the watch ended");
        }
    };

    tokio::time::timeout(PATIENCE, changes)
        .await
        .expect("the change never came");
}

/// Waits for the watch to end, which is how a caller learns its state is gone.
pub(crate) async fn ended<T>(watch: &mut Watch<T>)
where
    T: Watchable<Change: RemoteSend>,
{
    let end = async { while watch.changed().await {} };

    tokio::time::timeout(PATIENCE, end)
        .await
        .expect("the watch never ended");
}

/// Makes one test from the `async fn` `$test` for each database after it, named after the
/// database as in `a_delivery_sent_again_is_applied_once::mysql`. Without a list that is
/// every database. `$test` takes the [`Brawl`] it tests.
///
/// A test exists only while the feature of its database is on. It fails on a machine that
/// cannot start that database.
macro_rules! on_databases {
    ($test:ident) => {
        on_databases!($test: sqlite, postgresql, mysql);
    };
    ($test:ident: $($database:ident),+) => {
        mod $test {
            $($crate::common::on_databases!(@feature $test $database);)+
        }
    };
    // `cfg` takes the name of a feature as text, which these make from the database.
    (@feature $test:ident sqlite) => {
        $crate::common::on_databases!(@test $test sqlite "sqlite");
    };
    (@feature $test:ident postgresql) => {
        $crate::common::on_databases!(@test $test postgresql "postgresql");
    };
    (@feature $test:ident mysql) => {
        $crate::common::on_databases!(@test $test mysql "mysql");
    };
    (@test $test:ident $database:ident $feature:literal) => {
        #[cfg(feature = $feature)]
        #[tokio::test(flavor = "multi_thread")]
        async fn $database() {
            // A test awaits a whole server, a database and a panel. Unboxed, that future
            // nests deeper than rustc's limit of 128 allows when it works out its size.
            let brawl = Box::pin($crate::common::Brawl::$database()).await;
            Box::pin(super::$test(brawl)).await;
        }
    };
}

pub(crate) use on_databases;

/// `PUSH` as a push that puts `branch` on `sha`, or deletes it without one.
pub(crate) fn push(branch: &str, sha: Option<&str>) -> String {
    let mut push: Value = serde_json::from_str(PUSH).unwrap();
    push["ref"] = json!(format!("refs/heads/{branch}"));
    push["deleted"] = json!(sha.is_none());
    push["after"] = json!(sha.unwrap_or("0000000000000000000000000000000000000000"));

    push.to_string()
}

pub(crate) fn named<'a>(repositories: &'a [Repository], name: &str) -> Option<&'a Repository> {
    repositories
        .iter()
        .find(|repository| repository.name == name)
}

pub(crate) async fn id_of(api: &Api, name: &str) -> RepositoryId {
    let list = api.repositories.list().await.unwrap();

    named(&list.state, name).unwrap().id
}
