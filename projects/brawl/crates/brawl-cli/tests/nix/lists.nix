# A step for each element of a list, and a list made of another.
{
  stepsOf,
  each,
  ...
}: let
  ref = path: {"$ref" = path;};
  list = ref ["steps" "crates" "list"];
  name = ref ["element/1" "name"];
  crates = {
    step,
    types,
    ...
  }:
    step {
      run = "sh";
      out.list = types.list (types.record {
        name = types.string;
        deps = types.list types.string;
      });
    };
in {
  each = let
    s = stepsOf ({
        step,
        types,
        steps,
        ...
      } @ kit: {
        crates = crates kit;
        all = kit.each steps.crates.list (crate: {
          key = crate.name;
          after = crate.deps;
          do = step {
            run = "sh";
            args = [crate.name];
            out.url = types.string;
          };
        });
        after = step {
          run = "sh";
          args = [steps.all.results.toJson];
          when = steps.all.settled;
        };
      });
  in
    s.all
    == {
      kind = "each";
      over = ref ["steps" "crates" "list"];
      body = {
        key = ref ["item" "name"];
        after = ref ["item" "deps"];
        do = {
          kind = "step";
          run = each "sh";
          args = [(ref ["item" "name"])];
          out.url.type = "string";
        };
      };
    }
    && s.after.args == [{"$toJson" = ref ["steps" "all" "results"];}];
  # The element of an `each` inside another says how deep it is, so the
  # inner one still reads the outer.
  nested =
    (stepsOf ({
        step,
        steps,
        ...
      } @ kit: {
        crates = crates kit;
        all = kit.each steps.crates.list (crate: {
          key = crate.name;
          do = kit.each crate.deps (dep: {
            key = dep;
            do = step {
              run = "sh";
              args = [crate.name dep];
            };
          });
        });
      })).all.body.do
    == {
      kind = "each";
      over = ref ["item" "deps"];
      body = {
        key = ref ["item/1"];
        do = {
          kind = "step";
          run = each "sh";
          args = [(ref ["item" "name"]) (ref ["item/1"])];
        };
      };
    };
  # The function of a `map` or a `filter` is handed an element under a name
  # the plan holds, so the list can be any list.
  mapped =
    (stepsOf ({
        step,
        steps,
        ...
      } @ kit: {
        crates = crates kit;
        a = step {
          run = "sh";
          args = [
            (steps.crates.list.map (crate: crate.name)).toJson
            ((steps.crates.list.filter (crate: crate.name.matches "sdk-.*")).map (crate: crate.name)).toJson
          ];
        };
      })).a.args
    == [
      {
        "$toJson"."$map" = {
          of = list;
          "as" = "element/1";
          to = name;
        };
      }
      {
        "$toJson"."$map" = {
          of."$filter" = {
            of = list;
            "as" = "element/1";
            to."$matches" = [name "sdk-.*"];
          };
          "as" = "element/1";
          to = name;
        };
      }
    ];
  # A list made with `map` is a list like any other.
  chained =
    (stepsOf ({
        step,
        steps,
        ...
      } @ kit: {
        crates = crates kit;
        a = step {
          run = "sh";
          args = [
            ((steps.crates.list.map (crate: crate.name)).map (name: "crate ${name}")).toJson
            ((steps.crates.list.map (crate: crate.name)).filter (name: name.matches "sdk-.*")).toJson
          ];
        };
      })).a.args
    == (
      let
        names = {
          "$map" = {
            of = list;
            "as" = "element/1";
            to = name;
          };
        };
      in [
        {
          "$toJson"."$map" = {
            of = names;
            "as" = "element/1";
            to."$concat" = ["crate " (ref ["element/1"])];
          };
        }
        {
          "$toJson"."$filter" = {
            of = names;
            "as" = "element/1";
            to."$matches" = [(ref ["element/1"]) "sdk-.*"];
          };
        }
      ]
    );
  # A function inside another gives its element another name, so it reads
  # both.
  inside =
    (stepsOf ({
        step,
        steps,
        ...
      } @ kit: {
        crates = crates kit;
        a = step {
          run = "sh";
          args = [(steps.crates.list.map (crate: crate.deps.map (dep: "${crate.name}-${dep}"))).toJson];
        };
      })).a.args
    == [
      {
        "$toJson"."$map" = {
          of = list;
          "as" = "element/2";
          to."$map" = {
            of = ref ["element/2" "deps"];
            "as" = "element/3";
            to."$concat" = [(ref ["element/2" "name"]) "-" (ref ["element/3"])];
          };
        };
      }
    ];
  # A list read back from JSON has the elements its type says.
  ofJson =
    (stepsOf ({
      step,
      fromJson,
      types,
      event,
      ...
    }: {
      a = step {
        run = "sh";
        args = [((fromJson (types.list (types.record {n = types.string;})) event.sha).map (x: x.n)).toJson];
      };
    })).a.args
    == [
      {
        "$toJson"."$map" = {
          of."$fromJson" = {
            type = {
              type = "list";
              of = {
                type = "record";
                fields.n.type = "string";
              };
            };
            text = ref ["event" "sha"];
          };
          "as" = "element/1";
          to = ref ["element/1" "n"];
        };
      }
    ];
  # What `map` makes of each element is what an `each` over it is handed.
  eachOfMapped =
    (stepsOf ({
        step,
        steps,
        ...
      } @ kit: {
        crates = crates kit;
        all =
          kit.each (steps.crates.list.map (crate: {
            id = crate.name;
            needs = crate.deps;
          })) (crate: {
            key = crate.id;
            after = crate.needs;
            do = step {
              run = "sh";
              args = [crate.id];
            };
          });
      })).all.body
    == {
      key = ref ["item" "id"];
      after = ref ["item" "needs"];
      do = {
        kind = "step";
        run = each "sh";
        args = [(ref ["item" "id"])];
      };
    };
}
