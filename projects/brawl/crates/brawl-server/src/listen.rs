//! The listener: plain HTTP, or HTTPS on rustls with aws-lc.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::Router;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto;
use hyper_util::service::TowerToHyperService;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig};
use secrecy::ExposeSecret;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use crate::config::{Listener, Tls};

/// A client gets this long to finish the TLS handshake. Without a limit, one that connects
/// and then says nothing holds its task and its socket for good.
const HANDSHAKE: Duration = Duration::from_secs(10);

fn acceptor(tls: &Tls, http2: bool) -> anyhow::Result<TlsAcceptor> {
    let cert = tls.cert.read()?;
    let key = tls.key.read()?;
    let certs = CertificateDer::pem_slice_iter(cert.as_bytes()).collect::<Result<_, _>>()?;
    let key = PrivateKeyDer::from_pem_slice(key.expose_secret().as_bytes())?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()?;
    let config = if tls.client_ca.is_empty() {
        config.with_no_client_auth()
    } else {
        let mut roots = RootCertStore::empty();

        for client_ca in &tls.client_ca {
            let client_ca = client_ca.read()?;
            for cert in CertificateDer::pem_slice_iter(client_ca.as_bytes()) {
                roots.add(cert?)?;
            }
        }

        let verifier =
            WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider).build()?;

        config.with_client_cert_verifier(verifier)
    };
    let mut config = config.with_single_cert(certs, key)?;
    if http2 {
        config.alpn_protocols.push(b"h2".to_vec());
    }

    config.alpn_protocols.push(b"http/1.1".to_vec());

    Ok(Arc::new(config).into())
}

/// Serves `router` on `listener` as `settings` say. The address in `settings` is not used,
/// since `listener` is bound already.
pub async fn serve(
    listener: TcpListener,
    settings: &Listener,
    router: Router,
) -> anyhow::Result<()> {
    let acceptor = match &settings.tls {
        Some(tls) => {
            Some(acceptor(tls, settings.http2).context("reading the certificate and its key")?)
        }
        None => None,
    };
    let mut http = auto::Builder::new(TokioExecutor::new());
    // Over HTTP/2 a WebSocket is opened with an extended CONNECT (RFC 8441), which hyper
    // refuses unless it is allowed.
    http.http2().enable_connect_protocol();
    let http = if settings.http2 {
        http
    } else {
        http.http1_only()
    };

    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(error) => {
                // Out of file descriptors is the usual reason, and it passes. Waiting keeps
                // the loop from spinning until it does.
                tracing::warn!(%error, "a connection could not be accepted");
                tokio::time::sleep(Duration::from_secs(1)).await;

                continue;
            }
        };
        let acceptor = acceptor.clone();
        let http = http.clone();
        let service = TowerToHyperService::new(router.clone());

        tokio::spawn(async move {
            let Some(acceptor) = acceptor else {
                let stream = TokioIo::new(stream);
                let _ = http.serve_connection_with_upgrades(stream, service).await;

                return;
            };

            let Ok(Ok(stream)) = tokio::time::timeout(HANDSHAKE, acceptor.accept(stream)).await
            else {
                return;
            };

            let stream = TokioIo::new(stream);
            let _ = http.serve_connection_with_upgrades(stream, service).await;
        });
    }
}
