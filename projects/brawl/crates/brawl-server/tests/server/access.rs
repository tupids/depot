use axum::http::StatusCode;
use brawl_server::{Listener, Tls};
use brawl_server_api::{Error, Repositories, Sessions};
use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::common::*;

on_databases!(a_private_repository_is_only_for_those_github_lets_in);
async fn a_private_repository_is_only_for_those_github_lets_in(brawl: Brawl) {
    brawl.apply("installation", "1", INSTALLATION_CREATED).await;

    // Signed in, and GitHub says this user reaches the private repository.
    brawl.github.reachable.lock().unwrap().push(PRIVATE);
    let session = brawl.sign_in().await;
    let member = brawl.connect(Some(&session)).await;
    let user = member.sessions.current().await.unwrap().unwrap();
    assert_eq!(user.login, "gagbo");

    let list = member.repositories.list().await.unwrap().state;
    assert_eq!(list.len(), 3);
    let private = named(&list, "gagbo/Sizr").unwrap().id;
    let mut watch = member.repositories.get(private).await.unwrap();
    assert!(watch.state.repository.private);

    // Nobody is signed in on this connection. The repository does not exist for it.
    let anonymous = brawl.connect(None).await;
    assert_eq!(anonymous.sessions.current().await.unwrap(), None);
    assert_eq!(anonymous.repositories.list().await.unwrap().state.len(), 2);
    assert!(matches!(
        anonymous.repositories.get(private).await,
        Err(Error::NotFound)
    ));

    // A session token that was never given out signs nobody in.
    let stranger = brawl.connect(Some("not-a-session")).await;
    assert_eq!(stranger.sessions.current().await.unwrap(), None);
    assert!(matches!(
        stranger.repositories.get(private).await,
        Err(Error::NotFound)
    ));

    // GitHub takes the access away. The open watch ends, and asking again finds nothing.
    brawl.github.reachable.lock().unwrap().clear();
    ended(&mut watch).await;
    assert!(matches!(
        member.repositories.get(private).await,
        Err(Error::NotFound)
    ));
    assert_eq!(member.repositories.list().await.unwrap().state.len(), 2);

    // After a logout the same connection is anonymous, and so is the session.
    brawl.github.reachable.lock().unwrap().push(PRIVATE);
    assert_eq!(member.repositories.list().await.unwrap().state.len(), 3);
    member.sessions.logout().await.unwrap();
    assert_eq!(member.sessions.current().await.unwrap(), None);
    assert_eq!(member.repositories.list().await.unwrap().state.len(), 2);
    let again = brawl.connect(Some(&session)).await;
    assert_eq!(again.sessions.current().await.unwrap(), None);
}

on_databases!(a_repository_that_turns_private_leaves_those_without_access);
async fn a_repository_that_turns_private_leaves_those_without_access(brawl: Brawl) {
    brawl.apply("push", "1", &push("main", Some("a"))).await;
    let anonymous = brawl.connect(None).await;
    let mut list = anonymous.repositories.list().await.unwrap();
    let id = list.state[0].id;
    let mut watch = anonymous.repositories.get(id).await.unwrap();

    let mut privatized: Value = serde_json::from_str(REPOSITORY_DELETED).unwrap();
    privatized["action"] = json!("privatized");
    privatized["repository"] = serde_json::from_str::<Value>(PUSH).unwrap()["repository"].clone();
    privatized["repository"]["private"] = json!(true);
    brawl
        .apply("repository", "2", &privatized.to_string())
        .await;

    ended(&mut watch).await;
    until(&mut list, |list| list.is_empty()).await;
}

on_databases!(a_sign_in_needs_the_state_this_browser_was_given);
async fn a_sign_in_needs_the_state_this_browser_was_given(brawl: Brawl) {
    let callback = format!(
        "http://{}/auth/github/callback?code=a-code&state=expected",
        brawl.address
    );

    let without = brawl.http.get(&callback).send().await.unwrap();
    assert_eq!(without.status().as_u16(), 400);

    let another = brawl
        .http
        .get(&callback)
        .header("cookie", "__Host-brawl-oauth-state=another")
        .send()
        .await
        .unwrap();
    assert_eq!(another.status().as_u16(), 400);

    // The way in sends the browser to GitHub and remembers a state for the way back.
    let start = brawl
        .http
        .get(format!("http://{}/auth/github", brawl.address))
        .send()
        .await
        .unwrap();
    assert_eq!(start.status().as_u16(), 303);
    let location = start.headers()["location"].to_str().unwrap();
    assert!(location.starts_with(&brawl.config.forge.github().url));
    let cookie = start.headers()["set-cookie"].to_str().unwrap();
    let state = &cookie["__Host-brawl-oauth-state=".len()..cookie.find(';').unwrap()];
    assert!(location.contains(&format!("state={state}")));
}

// The transport does not depend on the database, so one is enough.
on_databases!(the_panel_connects_over_http2: sqlite);
async fn the_panel_connects_over_http2(brawl: Brawl) {
    let panel = connect_http2(brawl.address).await;

    assert!(panel.sessions.current().await.unwrap().is_none());
}

on_databases!(the_panel_connects_over_tls: sqlite);
async fn the_panel_connects_over_tls(brawl: Brawl) {
    let server = certified();
    let (tls, _files) = tls_files(&server, None);
    let address = brawl.listen(listener(tls, true)).await;

    // A browser speaks HTTP/2 over TLS, so that is all this client offers.
    let stream = tls_stream(address, &server, None, b"h2").await.unwrap();
    let panel = over_http2(stream, format!("https://localhost:{}/api", address.port())).await;

    assert!(panel.sessions.current().await.unwrap().is_none());
}

on_databases!(a_listener_without_http2_stays_on_http1: sqlite);
async fn a_listener_without_http2_stays_on_http1(brawl: Brawl) {
    let server = certified();
    let (tls, _files) = tls_files(&server, None);
    let address = brawl.listen(listener(tls, false)).await;

    assert!(turned_away(tls_stream(address, &server, None, b"h2").await).await);

    let stream = tls_stream(address, &server, None, b"http/1.1")
        .await
        .unwrap();
    let upgrade = request(address, Some(PANEL), None);
    let (socket, _) = tokio_tungstenite::client_async(upgrade, stream)
        .await
        .unwrap();
    let panel = panel(socket).await;

    assert!(panel.sessions.current().await.unwrap().is_none());
}

on_databases!(a_listener_can_ask_for_a_certificate: sqlite);
async fn a_listener_can_ask_for_a_certificate(brawl: Brawl) {
    let server = certified();
    let client = certified();
    let stranger = certified();
    let (tls, _files) = tls_files(&server, Some(&client));
    let address = brawl.listen(listener(tls, true)).await;

    assert!(turned_away(tls_stream(address, &server, None, b"h2").await).await);
    assert!(turned_away(tls_stream(address, &server, Some(&stranger), b"h2").await).await);

    let stream = tls_stream(address, &server, Some(&client), b"h2")
        .await
        .unwrap();
    let panel = over_http2(stream, format!("https://localhost:{}/api", address.port())).await;

    assert!(panel.sessions.current().await.unwrap().is_none());
}

// The stand-in for GitHub answers HTTPS here with a certificate no machine trusts, so the
// sign-in and the calls after it only work through the CA roots of the settings.
#[cfg(feature = "sqlite")]
#[tokio::test(flavor = "multi_thread")]
async fn github_is_reached_with_the_roots_of_the_settings() {
    let brawl = Box::pin(Brawl::sqlite_with_github_over_tls()).await;
    let session = Box::pin(brawl.sign_in()).await;
    let member = Box::pin(brawl.connect(Some(&session))).await;
    let user = member.sessions.current().await.unwrap().unwrap();

    assert_eq!(user.login, "gagbo");
}

fn listener(tls: Tls, http2: bool) -> Listener {
    Listener {
        http2,
        tls: Some(tls),
        ..Listener::default()
    }
}

on_databases!(a_page_at_an_allowed_origin_connects);
async fn a_page_at_an_allowed_origin_connects(brawl: Brawl) {
    let connected =
        tokio_tungstenite::connect_async(request(brawl.address, Some(ALLOWED), None)).await;

    assert!(connected.is_ok());
}

on_databases!(only_the_panel_connects_and_only_with_small_messages);
async fn only_the_panel_connects_and_only_with_small_messages(brawl: Brawl) {
    for origin in [None, Some("http://elsewhere.test")] {
        let refused = tokio_tungstenite::connect_async(request(brawl.address, origin, None))
            .await
            .unwrap_err();
        let tokio_tungstenite::tungstenite::Error::Http(response) = refused else {
            panic!("the upgrade failed in another way: {refused}");
        };

        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    // A message above the limit ends the connection instead of being read.
    let (mut socket, _) =
        tokio_tungstenite::connect_async(request(brawl.address, Some(PANEL), None))
            .await
            .unwrap();
    let large = Bytes::from(vec![0_u8; 2 * 1024 * 1024]);
    let _ = socket.send(Message::Binary(large)).await;
    let ending = async {
        while let Some(message) = socket.next().await {
            if message.is_err() || matches!(message, Ok(Message::Close(_))) {
                return;
            }
        }
    };
    tokio::time::timeout(PATIENCE, ending)
        .await
        .expect("the connection stayed open");
}
