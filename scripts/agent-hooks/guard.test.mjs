import test from "node:test";
import assert from "node:assert/strict";

import { changedPaths, findBlockedCommand, runCommand, stopFailures } from "./guard.mjs";

test("blocks destructive git commands", () => {
  assert.match(findBlockedCommand("git reset --hard HEAD"), /reset --hard/);
  assert.match(findBlockedCommand("git clean -fd"), /git clean/);
  assert.match(findBlockedCommand("git push origin main --force-with-lease"), /强制推送/);
});

test("blocks recursive deletion of broad targets", () => {
  assert.match(findBlockedCommand("sudo rm -rf /"), /递归强制删除/);
  assert.match(findBlockedCommand('rm -fr "$HOME"'), /递归强制删除/);
  assert.match(findBlockedCommand("rm -rf ."), /递归强制删除/);
});

test("allows scoped and read-only commands", () => {
  assert.equal(findBlockedCommand("rm -rf ./bin"), null);
  assert.equal(findBlockedCommand("git status --short"), null);
  assert.equal(findBlockedCommand("go test ./... -race"), null);
});

test("stop checks whitespace and runs targeted changed checks when files changed", () => {
  const calls = [];
  const run = (command, argumentsList) => {
    calls.push([command, argumentsList]);
    return { status: 0, stdout: "" };
  };

  assert.deepEqual(stopFailures(["packages/server/server/host.go"], run), []);
  assert.deepEqual(calls, [
    ["git", ["diff", "--check"]],
    ["make", ["check-changed"]],
  ]);
});

test("stop reports changed-check failures and still reports diff-check failures", () => {
  const run = (command) => {
    if (command === "git") {
      return { status: 1, stderr: "trailing whitespace" };
    }
    return { status: 2, stderr: "formatting failed" };
  };

  const failures = stopFailures(["new-file.go"], run);
  assert.equal(failures.length, 2);
  assert.match(failures[0], /git diff --check/);
  assert.match(failures[1], /make check-changed/);
  assert.match(failures[1], /formatting failed/);
});

test("stop skips changed checks when there are no changes", () => {
  const calls = [];
  const run = (command, argumentsList) => {
    calls.push([command, argumentsList]);
    return { status: 0, stdout: "" };
  };

  assert.deepEqual(stopFailures([], run), []);
  assert.deepEqual(calls, [["git", ["diff", "--check"]]]);
});

test("changed paths include tracked additions and untracked files", () => {
  const run = (command, argumentsList) => {
    assert.equal(command, "git");
    if (argumentsList[0] === "diff") {
      return { status: 0, stdout: "tracked.go\0" };
    }
    return { status: 0, stdout: "untracked.go\0" };
  };

  assert.deepEqual(changedPaths(run), ["tracked.go", "untracked.go"]);
});

test("finds tools through the login shell when the hook PATH is incomplete", () => {
  const calls = [];
  const spawn = (command, argumentsList) => {
    calls.push([command, argumentsList]);
    if (
      command === "gofmt" ||
      (command.endsWith("/gofmt") && command !== "/toolchain/bin/gofmt")
    ) {
      return { error: Object.assign(new Error("spawnSync gofmt ENOENT"), { code: "ENOENT" }) };
    }
    if (command === "/bin/zsh") {
      return { status: 0, stdout: "/toolchain/bin/gofmt\n" };
    }
    return { status: 0, stdout: "" };
  };

  const result = runCommand(
    "gofmt",
    ["-l", "packages/server/server/example.go"],
    30_000,
    spawn,
    { SHELL: "/bin/zsh", PATH: "/usr/bin:/bin" },
  );

  assert.equal(result.status, 0);
  assert.deepEqual(calls[0], ["gofmt", ["-l", "packages/server/server/example.go"]]);
  assert.deepEqual(calls.at(-2), ["/bin/zsh", ["-lc", "command -v gofmt"]]);
  assert.deepEqual(calls.at(-1), [
    "/toolchain/bin/gofmt",
    ["-l", "packages/server/server/example.go"],
  ]);
});

test("finds cargo through the login shell when PATH is incomplete", () => {
  const calls = [];
  const spawn = (command, argumentsList) => {
    calls.push([command, argumentsList]);
    if (
      command === "cargo" ||
      (command.endsWith("/cargo") && command !== "/toolchain/bin/cargo")
    ) {
      return { error: Object.assign(new Error("spawnSync cargo ENOENT"), { code: "ENOENT" }) };
    }
    if (command === "/bin/zsh") {
      return { status: 0, stdout: "/toolchain/bin/cargo\n" };
    }
    return { status: 0, stdout: "" };
  };

  const result = runCommand("cargo", ["fmt", "--check"], 30_000, spawn, {
    SHELL: "/bin/zsh",
    PATH: "/usr/bin:/bin",
  });

  assert.equal(result.status, 0);
  assert.deepEqual(calls[0], ["cargo", ["fmt", "--check"]]);
  assert.deepEqual(calls.at(-2), ["/bin/zsh", ["-lc", "command -v cargo"]]);
  assert.deepEqual(calls.at(-1), ["/toolchain/bin/cargo", ["fmt", "--check"]]);
});

test("finds Go tools through GOROOT when the hook PATH is incomplete", () => {
  const calls = [];
  const spawn = (command, argumentsList) => {
    calls.push([command, argumentsList]);
    if (calls.length === 1) {
      return { error: Object.assign(new Error("spawnSync go ENOENT"), { code: "ENOENT" }) };
    }
    return { status: 0, stdout: "" };
  };

  const result = runCommand("go", ["vet", "./..."], 30_000, spawn, {
    GOROOT: "/toolchain",
    PATH: "/usr/bin:/bin",
  });

  assert.equal(result.status, 0);
  assert.deepEqual(calls, [
    ["go", ["vet", "./..."]],
    ["/toolchain/bin/go", ["vet", "./..."]],
  ]);
});

test("finds tools in common installation directories when the hook PATH is incomplete", () => {
  const calls = [];
  const spawn = (command, argumentsList) => {
    calls.push([command, argumentsList]);
    if (calls.length === 1) {
      return { error: Object.assign(new Error("spawnSync uv ENOENT"), { code: "ENOENT" }) };
    }
    return { status: 0, stdout: "" };
  };

  const result = runCommand("uv", ["--version"], 30_000, spawn, {
    PATH: "/usr/bin:/bin",
  });

  assert.equal(result.status, 0);
  assert.deepEqual(calls, [
    ["uv", ["--version"]],
    ["/opt/homebrew/bin/uv", ["--version"]],
  ]);
});
