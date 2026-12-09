#!/usr/bin/env node
// Builds Kılavuz for this OS and adds the installers to a draft GitHub release.
//
//   node scripts/release.mjs <version> [--skip-tests]
//
// Run it on Linux first, then on Windows, with the same version:
//   1. Linux:   bumps the version (if needed), commits and pushes that, runs the tests, builds
//               .deb .rpm .AppImage, creates the draft release v<version> and uploads them.
//   2. Windows: `git pull`, then the same command: builds -setup.exe and .msi and adds them to
//               the same draft.
//   3. Edit the notes on GitHub and publish. The tag v<version> is created when you publish.
//
// Needs: git, node/npm (with `npm install` done in ui/), the Rust toolchain, and the GitHub CLI
// (`gh auth login`). It never changes a release that is already published.

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const UI = path.join(ROOT, "ui");
const BUNDLE = path.join(ROOT, "target", "release", "bundle");
const TAURI_CONF = path.join(ROOT, "crates", "kilavuz-app", "tauri.conf.json");
const CARGO_TOML = path.join(ROOT, "Cargo.toml");
const WINDOWS = process.platform === "win32";

/** The installers this OS builds: Tauri bundle name, its folder, and the file ending. */
const BUNDLES = WINDOWS
  ? [
      { bundle: "nsis", dir: "nsis", ext: "-setup.exe" },
      { bundle: "msi", dir: "msi", ext: ".msi" },
    ]
  : [
      { bundle: "deb", dir: "deb", ext: ".deb" },
      { bundle: "rpm", dir: "rpm", ext: ".rpm" },
      { bundle: "appimage", dir: "appimage", ext: ".AppImage" },
    ];

function fail(msg) {
  console.error(`\n✗ ${msg}`);
  process.exit(1);
}

function step(msg) {
  console.log(`\n▶ ${msg}`);
}

/** Runs a command with its output shown; stops the script if it fails. */
function run(cmd, args, opts = {}) {
  const r = spawnSync(cmd, args, { cwd: ROOT, stdio: "inherit", shell: WINDOWS, ...opts });
  if (r.status !== 0) fail(`${cmd} ${args.join(" ")} failed`);
}

/** Runs a command and returns its trimmed output (null if it fails). */
function read(cmd, args, opts = {}) {
  const r = spawnSync(cmd, args, { cwd: ROOT, encoding: "utf8", shell: WINDOWS, ...opts });
  return r.status === 0 ? r.stdout.trim() : null;
}

function cargoVersion() {
  const m = fs.readFileSync(CARGO_TOML, "utf8").match(/\[workspace\.package\][^[]*?\nversion\s*=\s*"([^"]+)"/);
  if (!m) fail("no version under [workspace.package] in Cargo.toml");
  return m[1];
}

function setVersion(version) {
  const toml = fs.readFileSync(CARGO_TOML, "utf8");
  fs.writeFileSync(CARGO_TOML, toml.replace(/(\[workspace\.package\][^[]*?\nversion\s*=\s*")[^"]+(")/, `$1${version}$2`));
  const conf = fs.readFileSync(TAURI_CONF, "utf8");
  fs.writeFileSync(TAURI_CONF, conf.replace(/("version"\s*:\s*")[^"]+(")/, `$1${version}$2`));
  run("npm", ["version", version, "--no-git-tag-version", "--allow-same-version"], { cwd: UI });
  run("cargo", ["update", "--workspace"]); // the workspace crates' versions in Cargo.lock
}

/** The draft's starting notes: the changes since the last release, and how to install. */
function draftNotes(version) {
  const last = read("git", ["describe", "--tags", "--abbrev=0"]);
  const log = read("git", ["log", "--no-merges", "--format=%s", last ? `${last}..HEAD` : "HEAD"]) ?? "";
  const changes = log
    .split("\n")
    .filter((s) => s && !/^(chore|ci|docs|test|build)(\(|:)/.test(s))
    .map((s) => s.replace(/^\w+(\([^)]*\))?:\s*/, ""))
    .map((s) => `- ${s.charAt(0).toUpperCase()}${s.slice(1)}`);
  return `<!-- Draft made by scripts/release.mjs: rewrite the changes for players before publishing. -->

### Changes
${changes.join("\n") || "- …"}

### Install
- **Windows**: \`-setup.exe\` or \`.msi\`. The installer isn't signed, so choose **More info → Run anyway** if SmartScreen warns.
- **Debian / Ubuntu**: \`sudo apt install ./Kilavuz_${version}_amd64.deb\`
- **Fedora / openSUSE**: \`sudo dnf install ./Kilavuz-${version}-1.x86_64.rpm\`
- **Other Linux**: \`chmod +x Kilavuz_${version}_amd64.AppImage\` and run it.

On first start, connect an AI provider. Kılavuz then downloads its speech models (about 530 MB, one time). See the [README](https://github.com/mdoganer/kilavuz#readme) for details.
`;
}

// ---------------------------------------------------------------------------------------------

const args = process.argv.slice(2);
const version = args.find((a) => !a.startsWith("--"));
const skipTests = args.includes("--skip-tests");
if (!version || !/^\d+\.\d+\.\d+$/.test(version)) {
  fail("usage: node scripts/release.mjs <version, e.g. 0.2.0> [--skip-tests]");
}
const tag = `v${version}`;

step("Checking the repository and GitHub sign-in");
if (read("git", ["branch", "--show-current"]) !== "main") fail("switch to the main branch first");
if (read("git", ["status", "--porcelain"])) fail("commit or stash your changes first (git status is not clean)");
if (read("gh", ["auth", "status"]) === null) fail("sign in to GitHub first: gh auth login");
run("git", ["fetch", "origin", "main"]);
if (read("git", ["rev-list", "--count", "HEAD..origin/main"]) !== "0") fail("main is behind GitHub: run git pull first");
const existing = read("gh", ["release", "view", tag, "--json", "isDraft", "-q", ".isDraft"]);
if (existing === "false") fail(`${tag} is already published; pick a new version`);

if (cargoVersion() !== version) {
  if (WINDOWS) fail(`the version is ${cargoVersion()}, not ${version}: run this on Linux first, then git pull`);
  step(`Setting the version to ${version}`);
  setVersion(version);
  run("git", ["add", "Cargo.toml", "Cargo.lock", "crates/kilavuz-app/tauri.conf.json", "ui/package.json", "ui/package-lock.json"]);
  run("git", ["commit", "-m", `chore: release ${tag}`]);
}
if (read("git", ["rev-list", "--count", "origin/main..HEAD"]) !== "0") {
  step("Pushing main (the release points at it, and the Windows build pulls it)");
  run("git", ["push", "origin", "main"]);
}

if (!skipTests) {
  step("Running the tests");
  run("cargo", ["test", "--workspace"]);
  run("npm", ["test"], { cwd: UI });
}

step(`Building ${BUNDLES.map((b) => b.bundle).join(", ")}`);
// Through ui's `tauri` script, which runs the CLI from the folder that holds tauri.conf.json.
run("npm", ["run", "tauri", "--", "build", "--bundles", BUNDLES.map((b) => b.bundle).join(",")], { cwd: UI });

const files = BUNDLES.map(({ dir, ext }) => {
  const folder = path.join(BUNDLE, dir);
  const name = fs.existsSync(folder) ? fs.readdirSync(folder).find((f) => f.includes(version) && f.endsWith(ext)) : undefined;
  if (!name) fail(`no ${ext} for ${version} in ${folder}`);
  return path.join(folder, name);
});

if (existing === null) {
  step(`Creating the draft release ${tag}`);
  const notes = path.join(ROOT, "target", `release-notes-${version}.md`);
  fs.writeFileSync(notes, draftNotes(version));
  const commit = read("git", ["rev-parse", "HEAD"]);
  run("gh", ["release", "create", tag, "--draft", "--title", `Kılavuz ${version}`, "--notes-file", notes, "--target", commit]);
}

step(`Uploading ${files.length} files to the draft ${tag}`);
run("gh", ["release", "upload", tag, ...files, "--clobber"]);

const url = read("gh", ["release", "view", tag, "--json", "url", "-q", ".url"]);
console.log(`\n✓ Draft ${tag} has: ${files.map((f) => path.basename(f)).join(", ")}`);
console.log(`  ${url}`);
console.log(WINDOWS ? "  Edit the notes and publish when ready." : "  Next: on Windows, git pull and run the same command; then edit the notes and publish.");
