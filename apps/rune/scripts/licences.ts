/**
 * Writes the licences the packaged app must carry to `target/packaging/LICENSES.txt`: those of the
 * crates it links on this system, and of the fonts, icons and data copied into this workspace.
 */
import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import path from "node:path";

interface Package {
  readonly id: string;
  readonly license: string | null;
  readonly manifest_path: string;
  readonly name: string;
  readonly source: string | null;
  readonly version: string;
}

interface Node {
  readonly deps: readonly {
    readonly dep_kinds: readonly { readonly kind: string | null }[];
    readonly pkg: string;
  }[];
  readonly id: string;
}

interface Metadata {
  readonly packages: readonly Package[];
  readonly resolve: { readonly nodes: readonly Node[] };
}

const root = path.resolve(import.meta.dirname, "..");
const LICENCE_FILE = /^(licen[cs]e|copying|notice|unlicense)/iu;

const COPIED = [
  ["Geist", "crates/kisa-kit/assets/fonts/LICENSE-geist.txt"],
  ["Geist Mono", "crates/kisa-kit/assets/fonts/LICENSE-geist-mono.txt"],
  ["Lucide icons", "crates/kisa-kit/src/icons/LICENSE-lucide.txt"],
  ["SQLite3 Multiple Ciphers", "third_party/sqlite3mc/LICENSE"],
  ["T3 Code and others", "../../THIRD_PARTY_NOTICES.md"],
  [
    "imapflow (names of special folders)",
    "crates/kisa-imap/src/LICENSE-imapflow.txt",
  ],
] as const;

const PLATFORMS: Partial<Record<NodeJS.Platform, string>> = {
  darwin: "aarch64-apple-darwin",
  linux: "x86_64-unknown-linux-gnu",
  win32: "x86_64-pc-windows-msvc",
};
/** On Linux another program draws the messages. */
const PROGRAMS = ["kisa-app", "kisa-message-view"];

const readMetadata = (): Metadata => {
  const result = spawnSync(
    "cargo",
    [
      "metadata",
      "--format-version=1",
      "--locked",
      `--filter-platform=${PLATFORMS[process.platform]}`,
    ],
    { cwd: root, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 }
  );
  if (result.status !== 0) {
    throw new Error(`cargo metadata failed: ${result.stderr}`);
  }
  return JSON.parse(result.stdout) as Metadata;
};

/** The packages linked into the app: what it depends on, without build scripts and tests. */
const linkedPackages = ({ packages, resolve }: Metadata) => {
  const nodes = new Map(resolve.nodes.map((node) => [node.id, node]));
  const seen = new Set<string>();
  const pending = packages
    .filter(({ name }) => PROGRAMS.includes(name))
    .map(({ id }) => id);

  for (let id = pending.pop(); id !== undefined; id = pending.pop()) {
    if (!seen.has(id)) {
      seen.add(id);
      for (const { dep_kinds, pkg } of nodes.get(id)?.deps ?? []) {
        if (dep_kinds.some(({ kind }) => kind === null)) {
          pending.push(pkg);
        }
      }
    }
  }
  return packages.filter(({ id, source }) => source !== null && seen.has(id));
};

const licenceFiles = (folder: string) =>
  readdirSync(folder, { withFileTypes: true })
    .filter((entry) => entry.isFile() && LICENCE_FILE.test(entry.name))
    .map(({ name }) => path.join(folder, name));

/** Packages of one repository often keep the licence only at its top. */
const licencesOf = (manifest: string) => {
  let folder = path.dirname(manifest);
  for (let level = 0; level < 3; level += 1) {
    const files = licenceFiles(folder);
    if (files.length > 0) {
      return files;
    }
    folder = path.dirname(folder);
    if (path.basename(folder) === "src" || !existsSync(folder)) {
      break;
    }
  }
  return [];
};

const byText = new Map<string, string[]>();
const add = (text: string, name: string) => {
  const key = text.trim();
  byText.set(key, [...(byText.get(key) ?? []), name]);
};

for (const [name, file] of COPIED) {
  add(readFileSync(path.join(root, file), "utf8"), name);
}

const withoutFile: string[] = [];
for (const { license, manifest_path, name, version } of linkedPackages(
  readMetadata()
)) {
  const label = `${name} ${version} (${license ?? "no licence named"})`;
  const files = licencesOf(manifest_path);
  if (files.length === 0) {
    withoutFile.push(label);
  }
  for (const file of files) {
    add(readFileSync(file, "utf8"), label);
  }
}
if (withoutFile.length > 0) {
  add(
    "These packages name their licence but ship no copy of its text.",
    withoutFile.join("\n")
  );
}

const output = path.join(root, "target/packaging/LICENSES.txt");
mkdirSync(path.dirname(output), { recursive: true });
writeFileSync(
  output,
  [...byText]
    .map(([text, names]) => `${names.join("\n")}\n\n${text}\n`)
    .join(`\n${"-".repeat(80)}\n\n`)
);
console.log(
  `${output}: ${byText.size} texts; ${withoutFile.length} packages ship none`
);
for (const name of withoutFile) {
  console.log(`  ${name}`);
}
