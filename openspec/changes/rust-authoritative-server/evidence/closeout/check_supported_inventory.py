#!/usr/bin/env python3
"""Run the Rust tests for every supported Go capability and print the crosswalk."""

import json
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[5]
INVENTORY = ROOT / "testdata/runtime-migration/server/capability-inventory.json"
BINDINGS = Path(__file__).resolve().with_name("inventory-binding-v2.json")

REMOTE = "projection_remote_lifecycle_spawn_states_despawn_order"
COMPANION = "projection_companion_lifecycle_spawn_states_despawn"
PROJECTIONS = {
    "event.domain.chat": "projection_chat_accepted_broadcast_and_rejects_sender_only",
    "event.domain.companion-despawn": COMPANION,
    "event.domain.companion-spawn": COMPANION,
    "event.domain.forget-chunks": "projection_chunk_snapshot_then_block_changes_then_forget",
    "event.domain.remote-player-despawn": REMOTE,
    "event.domain.remote-player-spawn": REMOTE,
    "event.domain.remote-player-states": REMOTE,
}


def main():
    ids = [row["id"] for row in json.loads(INVENTORY.read_text())["rows"]]
    bindings = json.loads(BINDINGS.read_text())
    if len(ids) != len(set(ids)) or sorted(ids) != sorted(
        row["id"] for row in bindings
    ):
        sys.exit("Duplicate, missing or unrecognized capability IDs")

    tests = {}
    for row in bindings:
        key = row["id"]
        if key in PROJECTIONS:
            tests[key] = ["publication_projection::" + PROJECTIONS[key]]
        elif row["status"] == "BOUND":
            tests[key] = [
                item["test"]
                for item in row["evidence"]
                if item["role"] in ("test", "test2")
            ]
        if not tests.get(key):
            sys.exit(f"No test for {key}")

    selectors = sorted({name for names in tests.values() for name in names})
    result = subprocess.run(
        [
            "cargo",
            "test",
            "--locked",
            "-p",
            "server",
            "--tests",
            "--",
            "--exact",
            *selectors,
        ],
        cwd=ROOT / "packages/engine",
        stdout=subprocess.PIPE,
        text=True,
    )
    if result.returncode:
        sys.exit(result.stdout)
    passed = Counter(re.findall(r"^test (\S+) \.\.\. ok$", result.stdout, re.MULTILINE))
    invalid = [name for name in selectors if passed[name] != 1]
    if invalid:
        sys.exit(f"Missing, skipped or ambiguous tests: {invalid}")
    for key in ids:
        print(key, *tests[key], sep="\t")
    print(f"PASS {len(ids)} capabilities, {len(selectors)} distinct tests")


if __name__ == "__main__":
    main()
