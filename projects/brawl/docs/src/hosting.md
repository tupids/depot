# Hosting the server

`brawl-server` is what the website talks to and what forges send their webhooks to. Running it takes
a database and a GitHub App.

## Settings

Settings come from a TOML file named with `--config`, from environment variables, or from both.

```toml
# The address people open brawl at.
public_url = "https://brawl.example.com"

[api]
# The address to listen on. Defaults to 127.0.0.1:8080.
listen = "0.0.0.0:8080"

# From the GitHub App.
[forge.github]
webhook_secret = "..."
client_id = "..."
client_secret = "..."

[service.db]
url = "postgresql://brawl@localhost/brawl"
```

A variable is `BRAWL_` and the setting in capitals, with `__` in place of each dot, as in
`BRAWL_SERVICE__DB__URL`. A variable goes over the file.

The database is PostgreSQL, MySQL or SQLite, chosen by its URL:

- `postgresql://brawl@localhost/brawl`
- `mysql://brawl@localhost/brawl`
- `sqlite:/var/lib/brawl/brawl.db?mode=rwc`, for one server on one machine.

## Starting

```sh
brawl-server --config brawl.toml migrate
brawl-server --config brawl.toml serve
```

`migrate` prepares the database, and `serve` runs the server. Any number of servers can run against
the same database.

## Upgrading

1. Replace every running server with the new build.
2. Run `brawl-server migrate` once from the new build.

The servers keep answering throughout.

While developing, `brawl-server migrate --undo db` takes the newest migration back out. It deletes
the data that migration added.

## The GitHub App

Create a GitHub App and set in it:

- **Webhook URL** to `<public url>/forge/github/webhook`, with a webhook secret.
- **Callback URL** to `<public url>/auth/github/callback`.
- **Events** to push, pull request and repository.

People sign in with GitHub, and see a private repository only if they can read it on GitHub.

## HTTPS

The server answers plain HTTP unless it is given a certificate:

```toml
[api.tls]
cert.path = "/etc/brawl/cert.pem"
key.path = "/etc/brawl/key.pem"
# Only let in clients that show a certificate from one of these CAs.
client_ca = [{ path = "/etc/brawl/clients.pem" }]

[outgoing.tls]
# Also trust these CA roots for GitHub.
roots = [{ path = "/etc/brawl/roots.pem" }]
# Trust the roots above alone, and none of the ones the machine trusts.
system_roots = false
```

Each of these names a PEM file. To put the PEM text in the settings instead, leave out `.path`, as
in `cert = "-----BEGIN CERTIFICATE-----..."`.

`client_ca` and `roots` are lists, so each can name several files.

`client_ca` and `[outgoing.tls]` are optional. `http2 = false` under `[api]` keeps every connection
on HTTP/1.1.

## Behind a proxy

Serve the website and the server under one address, over HTTPS. Send these paths to the server and
everything else to the website:

- `/api`, a WebSocket
- `/auth/`
- `/forge/`
