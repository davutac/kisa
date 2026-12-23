#!/usr/bin/env node

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { stdin as input, stdout as output } from "node:process";
import { createInterface } from "node:readline/promises";
import { parseArgs } from "node:util";

const APP_PATH = path.join(import.meta.dirname, "..", "apps", "rune");
const MANIFEST_PATH = path.join(APP_PATH, "Cargo.toml");

// Cargo.lock records the version of every crate in the workspace, so a release
// changes it along with the manifest.
const LOCKFILE_PATH = path.join(APP_PATH, "Cargo.lock");

const VERSION_PATTERN = /^\d+\.\d+\.\d+$/u;

// The first `version` of the manifest is the workspace's, which every crate has.
const MANIFEST_VERSION_PATTERN = /^version = "(?<version>[^"]+)"$/mu;
const BUMP_TYPES = new Set(["major", "minor", "patch"]);

const USAGE =
  "Usage: bun run release [major|minor|patch|x.y.z] [--dry-run] [--no-push] [--skip-check]";

const writeLine = (message = "") => {
  process.stdout.write(`${message}\n`);
};

const fail = (message) => {
  process.stderr.write(`${message}\n`);
  process.exit(1);
};

const run = (command, args, options = {}) => {
  if (options.dryRun === true) {
    writeLine(`$ ${[command, ...args].join(" ")}`);

    return "";
  }

  return execFileSync(command, args, {
    cwd: options.cwd,
    encoding: "utf-8",
    stdio: options.inherit === true ? "inherit" : "pipe",
  });
};

const readManifest = () => readFileSync(MANIFEST_PATH, "utf-8");

const readAppVersion = () => {
  const match = MANIFEST_VERSION_PATTERN.exec(readManifest());

  return match === null
    ? fail(`${MANIFEST_PATH} has no version.`)
    : match.groups.version;
};

const parseVersion = (version) => {
  const normalizedVersion = String(version);

  if (!VERSION_PATTERN.test(normalizedVersion)) {
    fail(`Expected a semantic version like 1.2.3, got "${version}".`);
  }

  return normalizedVersion.split(".").map((part) => Math.trunc(Number(part)));
};

const compareVersions = (left, right) => {
  const leftParts = parseVersion(left);
  const rightParts = parseVersion(right);

  for (const [index, leftPart] of leftParts.entries()) {
    const difference = leftPart - rightParts[index];

    if (difference !== 0) {
      return difference;
    }
  }

  return 0;
};

const bumpVersion = (currentVersion, bump) => {
  if (VERSION_PATTERN.test(bump)) {
    if (compareVersions(bump, currentVersion) <= 0) {
      fail(`Release version ${bump} must be greater than ${currentVersion}.`);
    }

    return bump;
  }

  if (!BUMP_TYPES.has(bump)) {
    fail(USAGE);
  }

  const [major, minor, patch] = parseVersion(currentVersion);

  if (bump === "major") {
    return `${major + 1}.0.0`;
  }

  if (bump === "minor") {
    return `${major}.${minor + 1}.0`;
  }

  return `${major}.${minor}.${patch + 1}`;
};

const assertCleanWorkingTree = () => {
  const status = run("git", ["status", "--porcelain"]);

  if (status.trim() !== "") {
    fail("Working tree must be clean before creating a release.");
  }
};

const assertTagAvailable = (tagName) => {
  try {
    run("git", ["show-ref", "--verify", "--quiet", `refs/tags/${tagName}`]);
    fail(`Tag ${tagName} already exists locally.`);
  } catch (error) {
    if (error.status !== 1) {
      throw error;
    }
  }

  try {
    run("git", [
      "ls-remote",
      "--exit-code",
      "--tags",
      "origin",
      `refs/tags/${tagName}`,
    ]);
    fail(`Tag ${tagName} already exists on origin.`);
  } catch (error) {
    if (error.status !== 2) {
      throw error;
    }
  }
};

const writeAppVersion = (nextVersion) => {
  writeFileSync(
    MANIFEST_PATH,
    readManifest().replace(
      MANIFEST_VERSION_PATTERN,
      `version = "${nextVersion}"`
    )
  );
};

const promptForRelease = async () => {
  if (input.isTTY !== true) {
    fail(USAGE);
  }

  const readline = createInterface({ input, output });

  try {
    const answer = await readline.question(
      "New version or bump (major/minor/patch): "
    );

    return answer.trim();
  } finally {
    readline.close();
  }
};

// A mistyped flag must stop the release, not be ignored: `--dryrun` would
// otherwise commit, tag, and push for real.
const parseArguments = () => {
  try {
    return parseArgs({
      allowPositionals: true,
      options: {
        "dry-run": { type: "boolean" },
        "no-push": { type: "boolean" },
        "skip-check": { type: "boolean" },
      },
    });
  } catch (error) {
    return fail(`${error.message}\n${USAGE}`);
  }
};

const { positionals, values } = parseArguments();

if (positionals.length > 1) {
  fail(USAGE);
}

const [bump] = positionals;
const isDryRun = values["dry-run"] === true;
const shouldPush = values["no-push"] !== true;
const shouldCheck = values["skip-check"] !== true;

const currentVersion = readAppVersion();

writeLine(`Current version: ${currentVersion}`);

const release = bump ?? (await promptForRelease());

if (release === "") {
  fail(USAGE);
}

if (!isDryRun) {
  assertCleanWorkingTree();
}

const nextVersion = bumpVersion(currentVersion, release);
const tagName = `v${nextVersion}`;

assertTagAvailable(tagName);

writeLine(`Releasing ${tagName}`);

if (isDryRun) {
  writeLine(
    `Would update ${MANIFEST_PATH} from ${currentVersion} to ${nextVersion}.`
  );
} else {
  writeAppVersion(nextVersion);
}

run("cargo", ["update", "--workspace"], {
  cwd: APP_PATH,
  dryRun: isDryRun,
  inherit: true,
});

if (shouldCheck) {
  run("bun", ["run", "check"], { dryRun: isDryRun, inherit: true });
}

run("git", ["add", MANIFEST_PATH, LOCKFILE_PATH], { dryRun: isDryRun });

run("git", ["commit", "-m", `Release ${tagName}`], {
  dryRun: isDryRun,
  inherit: true,
});

run("git", ["tag", tagName], { dryRun: isDryRun });

if (shouldPush) {
  run("git", ["push"], { dryRun: isDryRun, inherit: true });
  run("git", ["push", "origin", tagName], { dryRun: isDryRun, inherit: true });
}

writeLine(`${tagName} is ready.`);
