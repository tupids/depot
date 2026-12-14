# A value that is one of several things, and the state of a step, which is
# one.
{
  stepsOf,
  each,
  ...
}: let
  ref = path: {"$ref" = path;};
  site = {
    step,
    types,
    ...
  }:
    step {
      run = "sh";
      out.url = types.string;
    };
in {
  # What an arm holds is read under the name the plan holds next to the arms.
  match =
    (stepsOf ({
      step,
      types,
      steps,
      ...
    }: {
      a = step {
        run = "sh";
        out.r = types.union {
          ok = types.record {url = types.string;};
          err = types.int;
        };
      };
      b = step {
        run = "sh";
        args = [
          (steps.a.r.match {
            ok = ok: ok.url;
            err = code: "failed with ${code}";
          })
        ];
        when = steps.a.r.is.ok;
      };
    })).b
    == {
      kind = "step";
      run = each "sh";
      args = [
        {
          "$match" = {
            of = ref ["steps" "a" "r"];
            "as" = "arm/1";
            arms = {
              ok = ref ["arm/1" "url"];
              err."$concat" = ["failed with " (ref ["arm/1"])];
            };
          };
        }
      ];
      when."$is" = [(ref ["steps" "a" "r"]) "ok"];
    };
  # A match inside an arm of another names what it is handed differently,
  # so the inner one reads both. What is matched is any union, as one read
  # back from JSON is.
  nested =
    (stepsOf ({
      step,
      types,
      steps,
      fromJson,
      event,
      ...
    }: {
      a = step {
        run = "sh";
        out.r = types.union {
          ok = types.string;
          err = types.int;
        };
      };
      b = step {
        run = "sh";
        args = [
          (steps.a.r.match {
            ok = url:
              (fromJson (types.union {
                  yes = types.string;
                  no = types.int;
                })
                event.head).match {yes = text: "${url} ${text}";};
          })
        ];
      };
    })).b.args
    == [
      {
        "$match" = {
          of = ref ["steps" "a" "r"];
          "as" = "arm/2";
          arms.ok."$match" = {
            of."$fromJson" = {
              type = {
                type = "union";
                arms = {
                  yes.type = "string";
                  no.type = "int";
                };
              };
              text = ref ["event" "head"];
            };
            "as" = "arm/3";
            arms.yes."$concat" = [(ref ["arm/2"]) " " (ref ["arm/3"])];
          };
        };
      }
    ];
  # A value that can be missing is a union of `none` and `some`, and is
  # also read as the value itself.
  optional =
    (stepsOf ({
      step,
      types,
      steps,
      ...
    }: {
      a = step {
        run = "sh";
        out.o = types.optional (types.record {url = types.string;});
      };
      b = step {
        run = "sh";
        args = [(steps.a.o.match {some = o: o.url;}) steps.a.o.url];
        when = steps.a.o.is.some;
      };
    })).b
    == {
      kind = "step";
      run = each "sh";
      args = [
        {
          "$match" = {
            of = ref ["steps" "a" "o"];
            "as" = "arm/1";
            arms.some = ref ["arm/1" "url"];
          };
        }
        (ref ["steps" "a" "o" "url"])
      ];
      when."$is" = [(ref ["steps" "a" "o"]) "some"];
    };
  # The resource a `follow` wraps is a function of the state of a step,
  # where each state has what the step has by then.
  follow =
    (stepsOf ({
        step,
        resource,
        follow,
        steps,
        ...
      } @ kit: {
        site = site kit;
        notice = follow steps.site (state:
          resource {
            when = state.is.running;
            create = step {
              run = "sh";
              args = [
                (state.match {
                  running = run: run.log;
                  success = out: out.url;
                  failed = fail: fail.log;
                  pending = _: "queued";
                })
              ];
            };
          });
      })).notice
    == {
      kind = "follow";
      of = ref ["steps" "site"];
      resource = {
        kind = "resource";
        when."$is" = [(ref ["state"]) "running"];
        create = {
          kind = "step";
          run = each "sh";
          args = [
            {
              "$match" = {
                of = ref ["state"];
                "as" = "arm/1";
                arms = {
                  running = ref ["arm/1" "log"];
                  success = ref ["arm/1" "url"];
                  failed = ref ["arm/1" "log"];
                  pending = "queued";
                };
              };
            }
          ];
        };
      };
    };
  # Several steps are followed by name, and the function names the ones
  # it reads.
  followSeveral =
    (stepsOf ({
        step,
        resource,
        follow,
        steps,
        ...
      } @ kit: {
        web = site kit;
        api = site kit;
        notice = follow {inherit (steps) web api;} ({
          web,
          api,
        }:
          resource {
            when = web.is.success;
            create = step {
              run = "sh";
              args = [(api.match {success = out: out.url;})];
            };
          });
      })).notice.resource
    == {
      kind = "resource";
      when."$is" = [(ref ["state" "web"]) "success"];
      create = {
        kind = "step";
        run = each "sh";
        args = [
          {
            "$match" = {
              of = ref ["state" "api"];
              "as" = "arm/1";
              arms.success = ref ["arm/1" "url"];
            };
          }
        ];
      };
    };
}
