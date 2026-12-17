//! The server as its two kinds of clients meet it: GitHub posts webhooks, and a panel calls
//! the API over a WebSocket.
//!
//! Every test runs on SQLite, and again on a PostgreSQL and a MySQL it starts for itself
//! when `initdb` and `mysqld` are installed.

mod access;
mod common;
mod migrations;
mod watches;
mod webhooks;
