# iOS signing

tetherd signs in to an Apple ID to sign apps for your iPhones. Set it up in the page under **Access
› Settings › iOS signing**. Apple may ask for a two-factor code, which the page shows a field for.
Apps signed with a free account run for 7 days.

tetherd keeps the session and your picked team in its data folder, under `apple/`. It never keeps
the password. When Apple ends the session, the page asks you to sign in again.

## The anisette server

Apple only accepts a login that carries "anisette" headers, which vouch that the request comes from
a real Apple device. tetherd asks an anisette server for them, by default iloader's public one at
`https://ani.iloader.app`.

That server sees each login's anisette request, though never your password or session. To keep it on
your own machine, run the server yourself:

```bash
docker run -d --restart always --name anisette-v3 -p 6969:6969 \
  --volume anisette-v3_data:/home/Alcoholic/.config/anisette-v3/lib/ \
  dadoum/anisette-v3-server
```

and point tetherd at it in its config file:

```toml
anisette_server = "http://localhost:6969"
```

or with `--anisette-server http://localhost:6969`. The image is
[Dadoum/anisette-v3-server](https://github.com/Dadoum/anisette-v3-server), built for amd64, arm64
and 386. On first start it downloads Apple's libraries into the volume.

The server keeps nothing about you. This machine's provisioning lives in tetherd's `apple/anisette/`
and goes with each request, so switching servers keeps it. Deleting that folder makes Apple see a
new device, which means a fresh two-factor prompt.
