# The example of the document the rule syntax was agreed in, as the rules of
# the flake whose outputs are `self`. `when` and `pick` are written where the
# document has `if` and `then`, which nix keeps for itself.
self: {
  brawl = {
    step,
    resource,
    together,
    each,
    follow,
    approval,
    changed,
    define,
    any,
    toJson,
    data,
    secret,
    vaults,
    types,
    ...
  }: let
    sh = name: deps: text: {system}: let
      pkgs = self.legacyPackages.${system};
    in
      pkgs.writeShellApplication {
        inherit name text;
        runtimeInputs = deps pkgs;
      };

    # Data is the same on every machine, so it is built for one system.
    inherit (self.packages.x86_64-linux) website migrations;
    crateSrc = self.packages.x86_64-linux.source;
    stack = self.packages.x86_64-linux.billing-stack;

    # A resource with create, update and destroy
    comment = define ({
      repo,
      pr,
      body,
      token,
    }:
      resource {
        out = {
          id = types.int;
          url = types.string;
        };
        create = {
          run = sh "comment-create" (p: [p.gh]) ''
            gh api "repos/$1/issues/$2/comments" -f body="$3" \
              --jq '{id: .id, url: .html_url}' > "$BRAWL_OUTPUT"
          '';
          args = [repo pr "${body}"];
          env.GH_TOKEN = token;
          network = true;
        };
        # Editing keeps the comment, so its outputs are written again as
        # they were.
        update = prev: {
          run = sh "comment-edit" (p: [p.gh p.jq]) ''
            gh api -X PATCH "repos/$1/issues/comments/$2" -f body="$3" \
              --jq '{id: .id, url: .html_url}' > "$BRAWL_OUTPUT"
          '';
          args = [repo prev.id "${body}"];
          env.GH_TOKEN = token;
          network = true;
        };
        destroy = prev: {
          run = sh "comment-delete" (p: [p.gh]) ''
            gh api -X DELETE "repos/$1/issues/comments/$2" --silent || true
          '';
          args = [repo prev.id];
          env.GH_TOKEN = token;
          network = true;
        };
      });

    # A one-shot step
    notify = define ({
      text,
      webhook,
    }:
      step {
        run = sh "notify" (p: [p.curl p.jq]) ''
          jq -n --arg text "$1" '{text: $text}' \
            | curl -fsS -X POST -H 'content-type: application/json' -d @- "$WEBHOOK"
        '';
        args = [text];
        env.WEBHOOK = webhook;
        network = true;
      });

    # Commands on one machine, in order, sharing a folder
    bumpImage = define ({
      repo,
      image,
      read,
      write,
    }:
      together {
        commands = self: [
          {
            run = sh "clone" (p: [p.gh]) ''
              gh repo clone "$1" .
            '';
            args = [repo];
            env.GH_TOKEN = read;
            network = true;
          }
          {
            id = "edit";
            run = sh "set-image" (p: [p.yq-go p.git p.jq]) ''
              IMAGE="$1" yq -i '.image = strenv(IMAGE)' deploy/billing.yaml
              if git diff --quiet; then changed=false; else changed=true; fi
              jq -n --argjson changed "$changed" '{changed: $changed}' > "$BRAWL_OUTPUT"
            '';
            args = [image];
            out.changed = types.bool;
          }
          {
            id = "push";
            when = self.edit.changed;
            run = sh "push" (p: [p.git p.gh p.jq]) ''
              gh auth setup-git
              git commit -am "billing: $1"
              git push origin HEAD
              jq -n --arg commit "$(git rev-parse HEAD)" '{commit: $commit}' > "$BRAWL_OUTPUT"
            '';
            args = [image];
            env.GH_TOKEN = write;
            network = true;
            out.commit = types.string;
          }
        ];
        out = self: {inherit (self.push) commit;};
      });

    # A set of steps that other jobs include
    migrate = {databaseUrl}: {
      apply = step {
        run = sh "migrate" (p: [p.dbmate p.postgresql p.jq]) ''
          dbmate --migrations-dir "$1" up
          version="$(psql "$DATABASE_URL" -Atc 'select max(version) from schema_migrations')"
          jq -n --arg version "$version" '{version: $version}' > "$BRAWL_OUTPUT"
        '';
        args = [(data migrations)];
        env.DATABASE_URL = databaseUrl;
        network = true;
        out.version = types.string;
      };
    };
  in {
    secrets = {
      github = secret.githubApp {
        vault = vaults.repo;
        key = "github-app";
      };
      deploy = secret.awsRole {
        vault = vaults.custom "prod-aws";
        key = "deploy";
      };
      netlify = secret.raw {key = "netlify";};
      database = secret.raw {key = "billing-db";};
      cargo = secret.raw {key = "crates-io";};
      chat = secret.raw {key = "chat-webhook";};
    };

    # Pull request: a preview, and one comment that follows it
    jobs.preview = {
      on.pullRequest.into = ["main" "release/.*"];

      steps = {
        event,
        steps,
        secrets,
      }: {
        touched = changed {
          since = event.base;
          of = website;
        };

        # No update, so a new build replaces it: destroy, then create
        site = resource {
          when = steps.touched.changed;
          ttl = "72h";
          out = {
            id = types.string;
            url = types.string;
          };
          create = {
            run = sh "site-up" (p: [p.netlify-cli p.jq]) ''
              netlify deploy --dir "$1" --alias "$2" --json \
                | jq '{id: .deploy_id, url: .deploy_url}' > "$BRAWL_OUTPUT"
            '';
            args = [(data website) "pr-${event.number}"];
            env.NETLIFY_AUTH_TOKEN = secrets.netlify;
            network = true;
          };
          destroy = prev: {
            run = sh "site-down" (p: [p.netlify-cli p.jq]) ''
              netlify api deleteDeploy --data "$(jq -n --arg id "$1" '{deploy_id: $id}')" || true
            '';
            args = [prev.id];
            env.NETLIFY_AUTH_TOKEN = secrets.netlify;
            network = true;
          };
        };

        # Updated each time `site` changes state
        notice = follow steps.site (site:
          comment {
            when = steps.touched.changed;
            repo = event.repo;
            pr = event.number;
            token = secrets.github {pull_requests = "write";};
            body = site.match {
              pending = _: "Preview queued";
              running = run: "Deploying: ${run.log}";
              success = out: "Preview: ${out.url}";
              failed = fail: "Preview failed: ${fail.log}";
              blocked = _: "Preview could not run";
              expired = _: "Preview expired after 72h";
            };
          });
      };
    };

    # Push: included steps, a file handed past an approval, work that runs only on failure
    jobs.deploy = {
      on.push.branches = ["main"];
      lock = "deploy-billing";

      steps = {
        event,
        steps,
        secrets,
      }: {
        migration = migrate {databaseUrl = secrets.database;};

        plan = step {
          run = sh "tf-plan" (p: [p.terraform p.jq]) ''
            export TF_DATA_DIR="$PWD/.terraform"
            terraform -chdir="$1" init -input=false
            terraform -chdir="$1" plan -input=false -var "schema=$2" -out="$PWD/plan.bin"
            terraform -chdir="$1" show -json "$PWD/plan.bin" \
              | jq '{changes: (.resource_changes | length)}' > "$BRAWL_OUTPUT"
            jq -n --arg file "$PWD/plan.bin" '{file: $file}' > "$BRAWL_SECRET_OUTPUT"
          '';
          args = [stack steps.migration.apply.version];
          env = secrets.deploy.env;
          network = true;
          out.changes = types.int;
          secretOut.file = types.path; # a plan file can hold secrets
        };

        signoff = approval {
          from = ["team:release"];
          message = "Apply ${steps.plan.changes} changes to billing?";
          timeout = "24h";
        };

        apply = step {
          when = steps.signoff.approved;
          run = sh "tf-apply" (p: [p.terraform]) ''
            export TF_DATA_DIR="$PWD/.terraform"
            terraform -chdir="$1" init -input=false
            terraform -chdir="$1" apply -input=false "$2"
          '';
          args = [stack steps.plan.file];
          env = secrets.deploy.env;
          network = true;
        };

        alert = notify {
          when = any [steps.apply.failed steps.apply.blocked];
          text = "Deploy of ${event.sha} failed";
          webhook = secrets.chat;
        };
      };
    };

    # Tag: one step per crate, in dependency order
    jobs.publish = {
      on.tag.names = ["v[0-9]+\\.[0-9]+\\.[0-9]+"];

      steps = {
        steps,
        secrets,
      }: {
        crates = step {
          run = sh "list-crates" (p: [p.cargo p.jq]) ''
            cargo metadata --no-deps --format-version 1 --manifest-path "$1/Cargo.toml" \
              | jq '{list: [.packages[] | {
                  name,
                  deps: [.dependencies[] | select(.path != null) | .name]
                }]}' > "$BRAWL_OUTPUT"
          '';
          args = [crateSrc];
          out.list = types.list (types.record {
            name = types.string;
            deps = types.list types.string;
          });
        };

        releases = each steps.crates.list (crate: {
          key = crate.name;
          after = crate.deps;
          do = step {
            run = sh "publish" (p: [p.cargo p.jq]) ''
              CARGO_TARGET_DIR="$(mktemp -d)" \
                cargo publish --manifest-path "$1/Cargo.toml" -p "$2"
              jq -n --arg url "https://crates.io/crates/$2" '{url: $url}' > "$BRAWL_OUTPUT"
            '';
            args = [crateSrc crate.name];
            env.CARGO_REGISTRY_TOKEN = secrets.cargo;
            network = true;
            out.url = types.string;
          };
        });

        summary = notify {
          when = steps.releases.settled;
          text = toJson steps.releases.results;
          webhook = secrets.chat;
        };
      };
    };

    # Dispatch: fields filled in from the panel
    jobs.rollback = {
      on.dispatch.fields = {
        reason = types.string;
        version = {
          type = types.string;
          pattern = "[0-9]+\\.[0-9]+\\.[0-9]+";
          help = "The release to roll back to";
          placeholder = "1.0.0";
        };
      };

      steps = {
        event,
        secrets,
      }: {
        rollout = bumpImage {
          repo = "acme/deploy-config";
          image = "billing:${event.version}";
          read = secrets.github {contents = "read";};
          write = secrets.github {contents = "write";};
        };
      };
    };
  };
}
