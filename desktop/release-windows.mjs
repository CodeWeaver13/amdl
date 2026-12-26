// Prepare a local Windows release directory. Publication is a separate operation.
import {spawnSync} from "node:child_process";
import {createHash} from "node:crypto";
import {createReadStream, constants, existsSync, mkdirSync, readFileSync, writeFileSync, copyFileSync} from "node:fs";
import {fileURLToPath} from "node:url";
import path from "node:path";

const here = fileURLToPath(new URL(".", import.meta.url));
const [, , source, destination] = process.argv;
if (!source || !destination) throw new Error("Usage: node release-windows.mjs <NSIS setup.exe> <empty release directory>");
if (!process.env.TAURI_SIGNING_PRIVATE_KEY_PATH && !process.env.TAURI_SIGNING_PRIVATE_KEY)
  throw new Error("Set TAURI_SIGNING_PRIVATE_KEY_PATH to a signing key outside the repository.");
const config = JSON.parse(readFileSync(path.join(here, "src-tauri/tauri.conf.json"), "utf8"));
const version = config.version;
if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error("A stable release version is required.");
const filename = "amdl-studio_" + version + "_windows_x64-setup.exe";
const folder = path.resolve(destination);
mkdirSync(folder, {recursive: true, mode: 0o700});
const exe = path.join(folder, filename);
const cli = process.env.AMDL_TAURI_CLI || path.join(here, "node_modules/@tauri-apps/cli/tauri.js");
for (const name of [filename, filename + ".sig", filename + ".sha256", "latest.json"]) {
  if (existsSync(path.join(folder, name))) throw new Error("Destination already contains release files.");
}
copyFileSync(source, exe, constants.COPYFILE_EXCL);
const digest = createHash("sha256");
for await (const block of createReadStream(exe)) digest.update(block);
const sha256 = digest.digest("hex");
const signer = spawnSync(process.execPath, [cli, "signer", "sign", "--app-version", version, exe],
  {stdio: ["ignore", "ignore", "pipe"]});
if (signer.status !== 0) throw new Error("Tauri signing failed. Check key permissions, password and CLI version.");
const signature = readFileSync(exe + ".sig", "utf8").trim();
const url = "https://github.com/CodeWeaver13/amdl/releases/download/v" + version + "/" + filename;
const manifest = {
  version,
  notes: "AMDL Studio " + version + " · Windows x64",
  pub_date: new Date().toISOString(),
  platforms: {"windows-x86_64": {signature, url, sha256}},
};
const text = JSON.stringify(manifest, null, 2) + "\n";
const manifestPath = path.join(folder, "latest.json");
writeFileSync(manifestPath, text, {flag: "wx"});
writeFileSync(exe + ".sha256", sha256 + "  " + filename + "\n", {flag: "wx"});
// Verify with the same pinned key that ships in the app. Do not pass signing material to Cargo.
const cleanEnv = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith("TAURI_SIGNING_")));
const check = spawnSync("cargo", ["run", "--locked", "--release", "-p", "amdl-studio-core", "--example",
  "verify_release", "--", manifestPath, exe],
  {cwd: path.join(here, "src-tauri"), env: cleanEnv, stdio: "inherit"});
if (check.status !== 0) throw new Error("Verification failed. Do not publish these files.");
console.log(filename, sha256);
