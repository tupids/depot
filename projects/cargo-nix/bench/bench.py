"""Times one builder on one project.

It builds the builder's plan for the project from bench/flake.nix: a setup
script and each bench's steps, all scripts. Each bench and run gets a clean
tree from setup, then every step runs in order and is timed. What a step
writes to report/ in its work directory is recorded beside its time.
bench/README.md describes what is measured.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from collections.abc import Sequence
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path
from typing import IO


@dataclass(frozen=True)
class Step:
    name: str
    # Run with the work directory as its only argument, or None when the
    # builder has no such action.
    script: str | None


@dataclass
class Result:
    # Every measure of a step: seconds, maxRssMiB and what it reported, by run.
    values: dict[str, list[float]] = field(default_factory=dict)
    failed: bool = False
    skipped: bool = False


def output(command: Sequence[str], cwd: Path | None = None) -> str:
    return subprocess.run(
        command, check=True, capture_output=True, text=True, cwd=cwd
    ).stdout.strip()


def run_script(script: str, work: Path, log: IO[str], cwd: Path) -> tuple[bool, float, int]:
    """Whether it succeeded, its seconds and the peak resident memory of its
    process tree in KiB, from wait4."""
    start = time.monotonic()
    process = subprocess.Popen([script, str(work)], stdout=log, stderr=log, cwd=cwd)
    _, status, usage = os.wait4(process.pid, 0)
    process.returncode = os.waitstatus_to_exitcode(status)
    return process.returncode == 0, time.monotonic() - start, usage.ru_maxrss


def collect(work: Path, keep: Path) -> dict[str, float]:
    """Each file the step wrote to report/: its number, or its line count."""
    values: dict[str, float] = {}
    report = work / "report"
    if not report.is_dir():
        return values

    keep.mkdir(parents=True, exist_ok=True)
    for path in sorted(report.iterdir()):
        text = path.read_text().strip()
        try:
            values[path.name] = float(text)
        except ValueError:
            values[path.name] = len(text.splitlines())

        shutil.move(path, keep / path.name)

    return values


def table(rows: list[list[str]]) -> str:
    widths = [max(len(row[column]) for row in rows) for column in range(len(rows[0]))]
    return "\n".join(
        "  ".join(cell.ljust(width) for cell, width in zip(row, widths)).rstrip() for row in rows
    )


def show(value: float) -> str:
    return f"{value:.0f}" if value >= 1000 or value == int(value) else f"{value:.2f}"


def main() -> None:
    parser = argparse.ArgumentParser(prog="cargo-nix-bench", description=__doc__)
    parser.add_argument(
        "--runs", type=int, default=1, help="runs of each bench, of which the median is shown"
    )
    parser.add_argument("project", help="a directory in bench/projects")
    parser.add_argument("builder", help="one of the project's builders")
    parser.add_argument("benches", nargs="*", help="benches to run, all of them by default")
    arguments = parser.parse_args()

    repository = Path(output(["git", "rev-parse", "--show-toplevel"]))
    plan_path = output(
        [
            "nix",
            "build",
            "--no-link",
            "--print-out-paths",
            f"{repository}/bench#plans.{arguments.project}.{arguments.builder}",
        ]
    )
    plan = json.loads(Path(plan_path).read_text())
    benches = {name: [Step(**step) for step in steps] for name, steps in plan["benches"].items()}
    unknown = set(arguments.benches) - set(benches)
    if unknown:
        parser.error(
            f"no bench {', '.join(sorted(unknown))}. There are {', '.join(sorted(benches))}."
        )

    chosen = arguments.benches or sorted(benches)
    directory = (
        repository
        / "bench"
        / "results"
        / f"{datetime.now().strftime('%Y%m%d-%H%M%S')}-{arguments.project}-{arguments.builder}"
    )
    directory.mkdir(parents=True)
    results = {bench: {step.name: Result() for step in benches[bench]} for bench in chosen}
    with open(directory / "build.log", "w") as log, open(directory / "results.tsv", "w") as tsv:
        revision = output(["git", "rev-parse", "--short", "HEAD"])
        max_jobs = output(["nix", "config", "show", "max-jobs"])
        cores = output(["nix", "config", "show", "cores"])
        tsv.write(
            f"# {arguments.project} {arguments.builder} at {revision} on {os.uname().machine}, {os.cpu_count()} cpus, nix max-jobs {max_jobs}, cores {cores}\n"
        )
        print(f"results in {directory}", file=sys.stderr)
        for bench in chosen:
            for run in range(1, arguments.runs + 1):
                context = f"{arguments.project} {arguments.builder} {bench} run {run}"
                with tempfile.TemporaryDirectory() as temporary:
                    work = Path(temporary)
                    log.write(f"\n==> {context}: setup\n")
                    log.flush()
                    if not run_script(plan["setup"], work, log, repository)[0]:
                        sys.exit(f"{context}: setup failed, see {log.name}")

                    for step in benches[bench]:
                        result = results[bench][step.name]
                        if step.script is None:
                            result.skipped = True
                            continue

                        log.write(f"\n==> {context}: {step.name}\n")
                        log.flush()
                        ok, seconds, max_rss = run_script(step.script, work, log, repository)
                        if not ok:
                            result.failed = True
                            print(f"  {context}, {step.name}: failed", file=sys.stderr)
                            tsv.write(f"{bench}\t{run}\t{step.name}\tfailed\t\n")
                            break

                        values = {"seconds": seconds, "maxRssMiB": max_rss / 1024}
                        values.update(collect(work, directory / bench / f"run{run}" / step.name))
                        for key, value in values.items():
                            result.values.setdefault(key, []).append(value)
                            tsv.write(f"{bench}\t{run}\t{step.name}\t{key}\t{value}\n")

                        tsv.flush()
                        print(f"  {context}, {step.name}: {seconds:.1f}s", file=sys.stderr)

    for bench in chosen:
        keys = list(
            dict.fromkeys(key for result in results[bench].values() for key in result.values)
        )
        rows = [["step", *keys]]
        for name, result in results[bench].items():
            cells = [
                show(statistics.median(result.values[key])) if key in result.values else "-"
                for key in keys
            ]
            if result.failed:
                cells = ["failed" if cell == "-" else cell for cell in cells]

            rows.append([name, *cells])

        print(
            f"\n{arguments.project} {arguments.builder} {bench}, medians of {arguments.runs} runs"
        )
        print(table(rows))


if __name__ == "__main__":
    main()
