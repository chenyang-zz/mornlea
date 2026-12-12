#!/usr/bin/env node

import { existsSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const scriptPath = fileURLToPath(import.meta.url);
const repositoryRoot = resolve(dirname(scriptPath), "../..");

function shellSegments(command) {
  return command
    .split(/[;&|\n]+/)
    .map((segment) => segment.match(/"[^"]*"|'[^']*'|[^\s]+/g) ?? [])
    .filter((tokens) => tokens.length > 0);
}

function unquote(token) {
  if (
    token.length >= 2 &&
    ((token.startsWith('"') && token.endsWith('"')) ||
      (token.startsWith("'") && token.endsWith("'")))
  ) {
    return token.slice(1, -1);
  }
  return token;
}

export function findBlockedCommand(command) {
  if (typeof command !== "string" || command.trim() === "") {
    return null;
  }

  for (const tokens of shellSegments(command)) {
    const gitIndex = tokens.findIndex((token) => unquote(token) === "git");
    if (gitIndex >= 0) {
      const subcommand = unquote(tokens[gitIndex + 1] ?? "");
      const argumentsAfterGit = tokens.slice(gitIndex + 2).map(unquote);
      if (subcommand === "reset" && argumentsAfterGit.includes("--hard")) {
        return "禁止 git reset --hard；请使用可恢复、范围明确的操作";
      }
      if (
        subcommand === "clean" &&
        argumentsAfterGit.some(
          (argument) =>
            argument === "--force" || /^-[A-Za-z]*f[A-Za-z]*$/.test(argument),
        )
      ) {
        return "禁止强制 git clean；它可能删除用户未跟踪文件";
      }
      if (
        subcommand === "push" &&
        argumentsAfterGit.some((argument) =>
          ["-f", "--force", "--force-with-lease"].includes(argument),
        )
      ) {
        return "禁止强制推送；如确有需要必须由用户在 Hook 外明确执行";
      }
    }

    const rmIndex = tokens.findIndex((token) => unquote(token) === "rm");
    if (rmIndex >= 0) {
      const argumentsAfterRm = tokens.slice(rmIndex + 1).map(unquote);
      const options = argumentsAfterRm.filter((argument) => argument.startsWith("-"));
      const recursive = options.some(
        (option) => option === "--recursive" || /^-[A-Za-z]*r[A-Za-z]*$/.test(option),
      );
      const force = options.some(
        (option) => option === "--force" || /^-[A-Za-z]*f[A-Za-z]*$/.test(option),
      );
      const protectedTargets = new Set(["/", ".", "..", "~", "$HOME", "${HOME}"]);
      if (
        recursive &&
        force &&
        argumentsAfterRm.some((argument) => protectedTargets.has(argument))
      ) {
        return "禁止对根目录、仓库根目录或主目录执行递归强制删除";
      }
    }
  }

  return null;
}

export function runCommand(
  command,
  argumentsList,
  timeout = 120_000,
  spawn = spawnSync,
  environment = process.env,
) {
  const options = {
    cwd: repositoryRoot,
    encoding: "utf8",
    timeout,
    env: environment,
  };
  const direct = spawn(command, argumentsList, options);
  if (direct.error?.code !== "ENOENT" || !/^[A-Za-z0-9._+-]+$/.test(command)) {
    return direct;
  }

  if (["go", "gofmt"].includes(command)) {
    const roots = [environment.GOROOT, "/usr/local/go"];
    const gvmRoot = resolve(homedir(), ".gvm/gos");
    if (existsSync(gvmRoot)) {
      roots.push(
        ...readdirSync(gvmRoot)
          .sort((left, right) => right.localeCompare(left, undefined, { numeric: true }))
          .map((name) => resolve(gvmRoot, name)),
      );
    }
    for (const root of roots.filter(Boolean)) {
      const goTool = spawn(resolve(root, "bin", command), argumentsList, options);
      if (goTool.error?.code !== "ENOENT") {
        return goTool;
      }
    }
  }

  for (const directory of ["/opt/homebrew/bin", "/usr/local/bin"]) {
    const installed = spawn(resolve(directory, command), argumentsList, options);
    if (installed.error?.code !== "ENOENT") {
      return installed;
    }
  }

  const shell = environment.SHELL;
  if (!shell) {
    return direct;
  }
  const lookup = spawn(shell, ["-lc", `command -v ${command}`], options);
  if (lookup.error || lookup.status !== 0) {
    return direct;
  }
  const executable = (lookup.stdout ?? "")
    .split(/\r?\n/)
    .map((line) => line.trim())
    .find((line) => line.startsWith("/"));
  return executable ? spawn(executable, argumentsList, options) : direct;
}

const run = runCommand;

function commandFailure(label, result) {
  if (result.error) {
    return `${label} 无法运行：${result.error.message}`;
  }
  if (result.status === 0) {
    return null;
  }
  const details = `${result.stdout ?? ""}\n${result.stderr ?? ""}`.trim();
  return `${label} 失败${details ? `：\n${details}` : ""}`;
}

function nulSeparated(result, label) {
  const failure = commandFailure(label, result);
  if (failure) {
    throw new Error(failure);
  }
  return (result.stdout ?? "").split("\0").filter(Boolean);
}

export function changedPaths(execute = run) {
  const tracked = nulSeparated(
    execute("git", ["diff", "--name-only", "--diff-filter=ACMRD", "-z", "HEAD", "--"]),
    "读取已跟踪改动",
  );
  const untracked = nulSeparated(
    execute("git", ["ls-files", "--others", "--exclude-standard", "-z"]),
    "读取未跟踪改动",
  );
  return [...new Set([...tracked, ...untracked])].filter(
    (path) =>
      !path.startsWith(".worktrees/") &&
      !path.startsWith("midscene_run/") &&
      !path.startsWith("vendor/"),
  );
}

function changedGoFiles(paths) {
  return paths.filter((path) => path.endsWith(".go") && existsSync(resolve(repositoryRoot, path)));
}

function gofmtFailure(paths, execute = run) {
  const files = changedGoFiles(paths);
  if (files.length === 0) {
    return null;
  }
  const result = execute("gofmt", ["-l", ...files], 30_000);
  const failure = commandFailure("gofmt 检查", result);
  if (failure) {
    return failure;
  }
  const unformatted = (result.stdout ?? "").trim();
  return unformatted ? `以下 Go 文件尚未 gofmt：\n${unformatted}` : null;
}

export function stopFailures(paths, execute = run) {
  const failures = [];
  const diffCheck = execute("git", ["diff", "--check"], 30_000);
  const diffFailure = commandFailure("git diff --check", diffCheck);
  if (diffFailure) {
    failures.push(diffFailure);
  }

  if (paths.length > 0) {
    const check = execute("make", ["check-changed"], 600_000);
    const checkFailure = commandFailure("make check-changed", check);
    if (checkFailure) {
      failures.push(checkFailure);
    }
  }

  return failures;
}

function fail(message) {
  process.stderr.write(`[mornlea hook] ${message}\n`);
  process.exitCode = 2;
}

async function readInput() {
  let input = "";
  for await (const chunk of process.stdin) {
    input += chunk;
  }
  try {
    return JSON.parse(input || "{}");
  } catch (error) {
    throw new Error(`Hook 输入不是有效 JSON：${error.message}`);
  }
}

async function main() {
  const input = await readInput();
  const event = input.hook_event_name;

  if (event === "PreToolUse") {
    const command = input.tool_input?.command ?? input.tool_input?.cmd;
    const blocked = findBlockedCommand(command);
    if (blocked) {
      fail(blocked);
      return;
    }
    process.stdout.write("{}\n");
    return;
  }

  const paths = changedPaths();
  if (event === "PostToolUse") {
    const failure = gofmtFailure(paths);
    if (failure) {
      fail(failure);
      return;
    }
    process.stdout.write("{}\n");
    return;
  }

  if (event === "Stop") {
    const failures = stopFailures(paths);
    if (failures.length === 0) {
      process.stdout.write("{}\n");
      return;
    }
    const message = failures.map((failure, index) => `${index + 1}. ${failure}`).join("\n\n");
    if (input.stop_hook_active) {
      process.stdout.write(
        `${JSON.stringify({
          continue: true,
          systemMessage: `[mornlea hook] 复检仍未通过；为避免 Stop 循环，本次允许结束：\n${message}`,
        })}\n`,
      );
      return;
    }
    fail(`停止前检查未通过：\n${message}`);
    return;
  }

  process.stdout.write("{}\n");
}

if (resolve(process.argv[1] ?? "") === scriptPath) {
  main().catch((error) => fail(error.stack ?? error.message));
}
