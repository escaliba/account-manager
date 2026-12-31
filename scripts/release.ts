import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { $ } from "bun";

const ROOT = join(import.meta.dir, "..");
const KEY = join(homedir(), ".tauri", "account-manager.key");
const REPO = "https://github.com/escaliba/account-manager";
const NOTES_KEPT = 10;

const read = (path: string) => readFileSync(join(ROOT, path), "utf8");
const stop = (problem: string): never => {
  console.error(problem);
  process.exit(1);
};

$.cwd(ROOT);
const { version } = JSON.parse(read("package.json"));
const { productName, version: appVersion } = JSON.parse(read("src-tauri/tauri.conf.json"));
const crateVersion = /^version = "(.+)"/m.exec(read("src-tauri/Cargo.toml"))?.[1];
const sections = read("CHANGELOG.md").split(/^(?=## )/m);
const [newest] = sections;

if (appVersion !== version || crateVersion !== version) stop("The three versions differ");
if (!newest.startsWith(`## ${version} (`)) stop(`CHANGELOG.md doesn't start with ${version}`);
if ((await $`git status --porcelain`.text()).trim()) stop("Commit your changes first");
await $`git fetch -q origin main`;
const commit = (await $`git rev-parse HEAD`.text()).trim();
if (commit !== (await $`git rev-parse origin/main`.text()).trim()) stop("Push first");

const ask = `[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
(Get-Credential -UserName 'Update key' -Message 'Password of the update key').GetNetworkCredential().Password`;
const password = (await $`powershell -NoProfile -Command ${ask}`.text()).replace(/\r?\n$/, "");
if (!password) stop("The update key needs its password");
// apart from the build, so none of the packages used there can read the key
const sign = (file: string) =>
  $`bun run tauri signer sign --app-version ${version} ${file}`.quiet().env({
    ...process.env,
    TAURI_SIGNING_PRIVATE_KEY_PATH: KEY,
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD: password,
  });
const sample = join(tmpdir(), "account-manager-sample");
writeFileSync(sample, version);
await sign(sample).catch(() => stop("Wrong password"));

const unsigned = JSON.stringify({ bundle: { createUpdaterArtifacts: false } });
await $`bun run tauri build --bundles nsis --config ${unsigned}`.env({
  ...process.env,
  // file paths end up in the exe, and they have the Windows user name in them
  CARGO_ENCODED_RUSTFLAGS: `--remap-path-prefix=${homedir()}=~`,
});

const bundle = join(ROOT, "src-tauri/target/release/bundle");
const built = join(bundle, "nsis", `${productName}_${version}_x64-setup.exe`);
const out = join(bundle, "github");
await sign(built);
const name = `Account-Manager-${version}-setup.exe`;
mkdirSync(out, { recursive: true });
copyFileSync(built, join(out, name));
const latest = {
  version,
  notes: sections.slice(0, NOTES_KEPT).join(""),
  pub_date: new Date().toISOString(),
  platforms: {
    "windows-x86_64": {
      signature: readFileSync(`${built}.sig`, "utf8"),
      url: `${REPO}/releases/download/v${version}/${name}`,
    },
  },
};
writeFileSync(join(out, "latest.json"), JSON.stringify(latest, null, 2));
const points = newest.split("\n").slice(1).join("\n").trim();
writeFileSync(join(out, "notes.md"), points);

if (process.argv.includes("--dry")) stop(`Built in ${out}, nothing was published`);
const files = [join(out, name), join(out, "latest.json")];
const notes = join(out, "notes.md");
await $`gh release create v${version} ${files} --target ${commit} --title ${version} --notes-file ${notes}`;
