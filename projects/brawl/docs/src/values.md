# Type System

Types describe the outputs of a step, the fields of a dispatch and `fromJson`:

| Type                 | Holds                                                 |
| -------------------- | ----------------------------------------------------- |
| `types.string`       | text                                                  |
| `types.int`          | a whole number                                        |
| `types.number`       | a number                                              |
| `types.bool`         | true or false                                         |
| `types.path`         | a file stored and handed to every step that reads it  |
| `types.enum [ … ]`   | one of the values listed                              |
| `types.list t`       | elements of `t`                                       |
| `types.attrs t`      | values of `t` by name                                 |
| `types.optional t`   | `t`, or nothing                                       |
| `types.record { … }` | the fields listed, each of its own type               |
| `types.union { … }`  | one of several values, each under the name of its arm |

```nix
out.list = types.list (types.record {
  name = types.string;
  deps = types.list types.string;
});
```

`brawl check` refuses reading a field the type does not have.

Most of what a step reads, such as `event.sha`, is only known once the job runs. nix cannot look
inside such a value, so `if` and `==` do not work on it. Its methods do, and each is also a
function, so `a.eq b` is `eq a b`.

```nix
args = [ "pr-${event.number}" ];
when = steps.plan.changes.gt 0;
message = (steps.plan.changes.gt 1).pick "many changes" "one change";
```

## Conditions

| Method              | True if                                                       |
| ------------------- | ------------------------------------------------------------- |
| `a.eq b`            | `a` equals `b`                                                |
| `a.gt b`, `a.gte b` | `a` is greater, or greater or equal                           |
| `a.lt b`, `a.lte b` | `a` is less, or less or equal                                 |
| `a.matches "re"`    | the whole text matches the regular expression                 |
| `a.contains b`      | the list `a` has `b`                                          |
| `a.is.<value>`      | the enum or union `a` holds that value, as in `state.is.open` |
| `a.not`             | `a` does not hold                                             |

`any [ … ]` holds if one of its parts does, and `all [ … ]` if each does.

## Other values

| Method               | Gives                                              |
| -------------------- | -------------------------------------------------- |
| `cond.pick a b`      | `a` if `cond` holds, `b` if not                    |
| `list.length`        | the number of elements                             |
| `list.at i`          | the element at `i`                                 |
| `text.parseNumber`   | the number the text holds                          |
| `text.parseBool`     | the bool the text holds                            |
| `a.toJson`           | `a` as JSON text, for an argument                  |
| `list.map (x: …)`    | what the function gives for each element           |
| `list.filter (x: …)` | the elements the function holds for                |
| `union.match { … }`  | what the function of the arm the union holds gives |

`fromJson type text` reads JSON text as a value of a type:

```nix
names = (fromJson (types.list (types.record { name = types.string; })) steps.list.json).map (c: c.name);
```

## Unions

`match` takes a function for each arm. A `match` that leaves an arm out is optional:

```nix
body = site.match {
  success = out: "Preview: ${out.url}";
  failed = fail: "Failed: ${fail.log}";
};
```

An optional value is a union of `none` and `some`, and can also be read as the value itself:

```nix
args = [ (steps.a.o.match { some = o: o.url; }) steps.a.o.url ];
when = steps.a.o.is.some;
```
