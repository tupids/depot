# A condition, and the other things a value can be asked, as the plan
# holds them.
{stepsOf, ...}: let
  s = stepsOf ({
    step,
    types,
    steps,
    eq,
    not,
    any,
    all,
    ...
  }: let
    on = when:
      step {
        run = "sh";
        inherit when;
      };
  in {
    n = step {
      run = "sh";
      out = {
        n = types.int;
        t = types.string;
        e = types.enum ["a" "b"];
        l = types.list types.string;
      };
    };
    a = on (steps.n.n.eq 0);
    b = on (steps.n.n.eq 0).not;
    # What a value can be asked is also a function of its own.
    c = on (not (eq steps.n.n 0));
    d = on (any [steps.n.failed steps.n.blocked]);
    e = on (all [(steps.n.n.gte 1) (steps.n.n.lt 9)]);
    f = on steps.n.e.is.b;
    g = on (steps.n.t.matches "v.*");
    h = on (steps.n.l.contains "x");
    i = step {
      run = "sh";
      args = [((steps.n.n.gt 1).pick "many" "one") steps.n.l.length (steps.n.l.at 0) steps.n.t.parseNumber steps.n.t.parseBool steps.n.l.toJson];
    };
  });
  n."$ref" = ["steps" "n" "n"];
  t."$ref" = ["steps" "n" "t"];
  l."$ref" = ["steps" "n" "l"];
  eq."$eq" = [n 0];
in {
  compared = s.a.when == eq && s.b.when == {"$not" = eq;} && s.c.when == s.b.when;
  several =
    s.d.when
    == {"$any" = [{"$ref" = ["steps" "n" "failed"];} {"$ref" = ["steps" "n" "blocked"];}];}
    && s.e.when == {"$all" = [{"$gte" = [n 1];} {"$lt" = [n 9];}];};
  oneOf = s.f.when == {"$is" = [{"$ref" = ["steps" "n" "e"];} "b"];};
  text = s.g.when == {"$matches" = [t "v.*"];} && s.h.when == {"$contains" = [l "x"];};
  values =
    s.i.args
    == [
      {"$pick" = [{"$gt" = [n 1];} "many" "one"];}
      {"$length" = l;}
      {"$at" = [l 0];}
      {"$parseNumber" = t;}
      {"$parseBool" = t;}
      {"$toJson" = l;}
    ];
}
