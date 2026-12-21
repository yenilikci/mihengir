"""Dispatch the full ignored corpus without relying on substring filters."""

import json
import os
import subprocess
import sys
from collections import Counter

SEEDS = ("gate", "seed_1", "seed_2")
HALVES = ("first", "second")
MESH = ["full_corpus_fails_only_the_known_cases", "more_seeds_fail_only_the_known_cases"]
CARGO = ["cargo", "test", "--release", "--locked", "-p", "mihengir-bench-robustness",
         "--test", "corpus", "--", "--ignored"]


def pipelines(seed):
    key = "full_corpus" if seed == "gate" else seed
    return [f"{kind}_{key}_is_never_wrong_and_fails_only_the_known_operations"
            for kind in ("pipeline", "curved")]


def inventory():
    return MESH + [test for seed in SEEDS for test in pipelines(seed)]


def plan():
    return [dict(id=f"{seed}_{half}", half=half,
                 tests=pipelines(seed) + (MESH if (seed, half) == ("gate", "first") else []))
            for seed in SEEDS for half in HALVES]


def validate(rows, actual=None):
    if actual is not None and Counter(actual) != Counter(inventory()):
        raise ValueError(f"Unexpected ignored test inventory: {actual}")
    expected = Counter((test, half) for test in inventory()
                       for half in (("first",) if test in MESH else HALVES))
    assigned = Counter((test, row["half"]) for row in rows for test in row["tests"])
    if (assigned != expected or any(not row["tests"] for row in rows)
            or len({row["id"] for row in rows}) != len(rows) or len(rows) != 6):
        raise ValueError(f"Incomplete or duplicate corpus assignments: {rows}")


def passed(changes, code, status, outputs):
    if changes != "success":
        return False
    if code == "false":
        return status == "skipped"
    return code == "true" and status == "success" and all(
        outputs.get(row["id"]) == "ok" for row in plan())


def run(rows, shard):
    listing = subprocess.check_output(CARGO + ["--list"], text=True)
    validate(rows, [line[:-6] for line in listing.splitlines() if line.endswith(": test")])
    row, = [row for row in rows if row["id"] == shard]
    subprocess.run(CARGO + ["--exact", "--show-output", *row["tests"]],
                   env=dict(os.environ, MIHENGIR_CORPUS_HALF=row["half"]), check=True)


if __name__ == "__main__":
    matrix = plan()
    validate(matrix)
    if sys.argv[1:] == ["matrix"]:
        print("matrix=" + json.dumps([row["id"] for row in matrix]))
    elif sys.argv[1:] == ["gate"]:
        if not passed(os.environ["CHANGES"], os.environ["CODE"], os.environ["SHARDS"],
                      json.loads(os.environ["RESULTS"])):
            sys.exit("Incomplete corpus run")
    else:
        run(matrix, sys.argv[1])
