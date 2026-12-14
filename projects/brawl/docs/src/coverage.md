# Coverage

A project declares where its coverage reports are:

```nix
coverage = {
  reports.unit = "${self.checks.x86_64-linux.tests.coverage}/lcov.info";
};
```

`reports` is the lcov report of each check by name, or a list of them.

For a report from each system, map over the `systems` the rules are handed:

```nix
reports.unit = map (system: "${self.checks.${system}.tests.coverage}/lcov.info") systems;
```

The [`coverage` step](steps.md#coverage) compares it with another commit's, and has `hasChanges` and
`markdown`:

```nix
report = coverage { against = event.base; };
```
