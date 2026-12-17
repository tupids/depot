# Goals

Where the project is headed.

## Features

- [x] CI rules written in nix
- [x] Checking the rules and printing the step graph with `brawl plan`
- [ ] Building, testing and checking
- [ ] Skipping steps whose inputs did not change
- [ ] Merge queue
- [ ] Coverage tracking
- [ ] Benchmark tracking
- [ ] Releases
- [ ] Deployments
- [ ] Previews
- [ ] Dependency and CVE updates
- [ ] Cron jobs
- [ ] Job dispatch
- [ ] Secrets

## Pure Steps

A step runs again only when:

- its definition changed: its program, arguments, environment or which secrets it is given, or
- an output it reads from another step changed.

Otherwise it is skipped, and its outputs are taken from the last run. So a change reruns only the
steps it reaches.

Each pull request or branch is compared with its own last run. Older runs are not kept, and one pull
request never reuses another's results. A step with `rerun = true;` always runs.

A `resource` remembers what was last applied, so it is updated, replaced or torn down only when what
it reads changed.

## Hosting

Every part is written in Rust and can be self-hosted. Nothing depends on one cloud provider, so
builders can run on any of them, several at once, or on your own machines. One deployment serves
many repositories, each with its own plan.

- **The controller** schedules jobs and keeps them running. It is small and runs as several copies.
- **Evaluators** turn rules into plans. They are made on demand and scale to zero.
- **Builders** build derivations and run steps. They are made on demand, scale to zero and can be
  spot instances.
- **The server** answers the website and takes the webhooks of forges. It runs as several copies.
  [Hosting the server](hosting.md) shows how to run it.
- **The website** is static and rendered in the browser. It shows each build, its outputs, its build
  graph and its closure diff, and is the panel for approvals and dispatches.

State lives in one database, PostgreSQL, MySQL or SQLite, and that is all brawl needs to run.
[Apache Iggy](https://iggy.apache.org/) as the message queue, ClickHouse for metrics, logs and
search, and Redis as a cache are optional additions planned for larger deployments.
