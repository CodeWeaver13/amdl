// Offline Windows build input. Reuse *only* the pinned external tools and
// original blank guest from a verified public distribution, never installed data.
import {createHash} from "node:crypto";
import {spawnSync} from "node:child_process";
import {createReadStream, cpSync, existsSync, mkdirSync, mkdtempSync, renameSync, rmSync} from "node:fs";
import {fileURLToPath} from "node:url";
import path from "node:path";

const here = fileURLToPath(new URL(".", import.meta.url));
const root = path.resolve(here, "..");
const baseHash = "8b04333d7164c7a489febfeb46a4acdd28d86d35d42605759c991432abe20eb6";
const loaderHash = "86545b66cdb0603bc26b626fb9ad610cb6e71f28d468f5ea66df23b03dda96d5";
const hash = async filename => {
  const dig = createHash("sha256");
  for await (const bytes of createReadStream(filename)) dig.update(bytes);
  return dig.digest("hex");
};

export async function stageWindows(source, generated, target) {
  const base = path.resolve(source);
  if (await hash(base) !== baseHash) throw new Error("Expected original v0.1.4 Windows x64 installer.");
  mkdirSync(generated, {recursive: true});
  const scratch = mkdtempSync(path.join(generated, ".staging-"));
  try {
    const archive = spawnSync(process.env.AMDL_7Z || "7z", [
      "x", "-y", "-o" + scratch, base, "amdl-runtime/bin/amdl.exe", "amdl-runtime/bin/amdl-catalog.exe",
      "amdl-runtime/bin/ffmpeg.exe", "amdl-runtime/ffmpeg-licenses/*", "amdl-runtime/wrapper/*",
    ], {stdio: "inherit"});
    if (archive.status !== 0) throw new Error("7-Zip failed to extract Windows components.");
    const runtime = path.join(scratch, "amdl-runtime");
    for (const resource of ["bin/amdl.exe", "bin/amdl-catalog.exe", "bin/ffmpeg.exe",
      "wrapper/qemu/qemu-system-x86_64.exe", "wrapper/blank-data.img.gz",
      "wrapper/vmlinuz", "wrapper/wrapper-initramfs.cpio.gz", "ffmpeg-licenses"]) {
      if (!existsSync(path.join(runtime, resource))) throw new Error("Missing " + resource);
    }
    if (existsSync(path.join(runtime, "bin/amdl-web.exe"))) throw new Error("Unexpected legacy server.");
    for (const name of ["static", "config.default.yaml", "catalog.go", "catalog_plan.go", "amdl-track-events.patch"]) {
      cpSync(path.join(root, name), path.join(runtime, name), {recursive: true});
    }
    if (target === "x86_64-pc-windows-gnu") {
      const metadata = spawnSync("cargo", ["metadata", "--locked", "--format-version", "1", "--filter-platform", target],
        {cwd: path.join(here, "src-tauri"), encoding: "utf8", maxBuffer: 32 << 20});
      if (metadata.status !== 0) throw new Error("Unable to resolve locked WebView2 runtime.");
      const webview = JSON.parse(metadata.stdout).packages.find(p => p.name === "webview2-com-sys");
      if (!webview) throw new Error("Missing webview2-com-sys.");
      const dll = path.join(path.dirname(webview.manifest_path), "x64/WebView2Loader.dll");
      if (await hash(dll) !== loaderHash) throw new Error("WebView2 loader does not match the pinned version.");
      cpSync(dll, path.join(generated, "WebView2Loader.dll"));
    }
    const destination = path.join(generated, "runtime");
    rmSync(destination, {recursive: true, force: true});
    renameSync(runtime, destination);
  } finally {
    rmSync(scratch, {recursive: true, force: true});
  }
}
