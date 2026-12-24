/**
 * Puts what `rune bundle` made on each system under the names a release has, and writes what tells
 * installed copies about it: `latest.json` for this app, and `latest-mac.yml`, `latest.yml` and
 * `latest-linux.yml` for the Electron app, Kisa up to 0.2.4, which updates into this one.
 *
 *   bun scripts/release-feed.ts <folder to write> <address the files will be at> <bundle folder>...
 */
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";

interface Bundle {
  readonly artifacts: readonly {
    readonly format: string;
    readonly path: string;
  }[];
  readonly notarized: boolean;
  readonly version: string;
}

/**
 * What each is called, which links and the Electron app's updater rely on; what Rune's updater calls
 * it; and which feed of the Electron app names it, with what the feed adds.
 *
 * Rune installs the archives and the AppImage. The others are for the browser to fetch, and for
 * the Electron app on Windows, which runs the setup file.
 */
const FILES = {
  "app-zip": {
    // macOS 13, as that app's updater counts: it compares the version of Darwin.
    electron: ["latest-mac.yml", "minimumSystemVersion: 22.0.0\n"],
    name: "Kisa-mac-arm64.zip",
    target: "darwin-aarch64",
  },
  appimage: {
    electron: ["latest-linux.yml", ""],
    name: "Kisa-linux-x86_64.AppImage",
    target: "linux-x64-appimage",
  },
  dmg: {
    electron: undefined,
    name: "Kisa-mac-arm64.dmg",
    target: "macos-arm64-dmg",
  },
  "win-setup": {
    electron: ["latest.yml", ""],
    name: "Kisa-windows-setup.exe",
    target: "windows-x64-setup",
  },
  "win-zip": {
    electron: undefined,
    name: "Kisa-windows-x64.zip",
    target: "windows-x86_64",
  },
} as const;

const [release, address, ...folders] = process.argv.slice(2);

if (!(release && address && folders.length > 0)) {
  throw new Error(
    "Give the folder to write, the files' address and the folders of the bundles."
  );
}

mkdirSync(release, { recursive: true });

const bundles = folders.map((folder) => ({
  ...(JSON.parse(
    readFileSync(path.join(folder, "Kisa.bundle.json"), "utf-8")
  ) as Bundle),
  folder,
}));
const [{ version }] = bundles;

if (bundles.some((bundle) => bundle.version !== version)) {
  throw new Error("The bundles are of different versions.");
}

const files = bundles.flatMap(({ artifacts, folder, notarized }) =>
  artifacts.flatMap((made) => {
    if (!(made.format in FILES)) {
      return [];
    }

    const file = FILES[made.format as keyof typeof FILES];
    const isForMac = made.format === "app-zip" || made.format === "dmg";

    // Installed copies refuse any other. A server on this computer is for trying updates out.
    if (isForMac && !(notarized || address.startsWith("http://127.0.0.1:"))) {
      throw new Error("Only a notarized app can be released.");
    }

    // The path is that of the computer that made it.
    const source = path.join(folder, made.path.split(/[/\\]/u).at(-1) ?? "");
    const bytes = readFileSync(source);
    copyFileSync(source, path.join(release, file.name));

    return [
      {
        ...file,
        sha256: createHash("sha256").update(bytes).digest("hex"),
        sha512: createHash("sha512").update(bytes).digest("base64"),
        size: bytes.length,
      },
    ];
  })
);

// `crates/kisa-updates/src/released.rs` expects these names.
const feed = {
  app: "kisa",
  artifact: "desktop",
  channel: "stable",
  release: {
    targets: Object.fromEntries(
      files.map(({ name, sha256, size, target }) => [
        target,
        { sha256, size, url: `${address}/${name}` },
      ])
    ),
    version,
  },
  schema: 1,
  sequence: Math.floor(Date.now() / 1000),
};
writeFileSync(
  path.join(release, "latest.json"),
  `${JSON.stringify(feed, null, 2)}\n`
);

for (const { electron, name, sha512, size } of files) {
  if (electron) {
    const [feedName, more] = electron;
    writeFileSync(
      path.join(release, feedName),
      `version: ${version}
files:
  - url: ${name}
    sha512: ${sha512}
    size: ${size}
path: ${name}
sha512: ${sha512}
${more}releaseDate: '${new Date().toISOString()}'
`
    );
  }
}

console.log(`${release}: ${version}, ${files.map(({ name }) => name).join(", ")}`);
