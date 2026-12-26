import {createHash} from "node:crypto";
import {spawnSync} from "node:child_process";
import {cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, statSync, writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import path from "node:path";
import {fileURLToPath} from "node:url";
import {gzipSync} from "node:zlib";


const here = fileURLToPath(new URL(".", import.meta.url));
const project = path.resolve(here, "..");
const workspace = path.resolve(project, "../..");
const upstreamCommit = "aff18f0d414df6128571eb4e2e1fc5804cb964f5";
const upstreamVersion = "v0.1.4";
const os = process.platform;
const arch = process.arch;
const targets = {
  "linux-x64": ["x86_64-unknown-linux-gnu", "linux", "amd64", "manylinux2014_x86_64",
    "https://files.pythonhosted.org/packages/a0/2d/43c8522a2038e9d0e7dbdf3a61195ecc31ca576fb1527a528c877e87d973/imageio_ffmpeg-0.6.0-py3-none-manylinux2014_x86_64.whl",
    "c7e46fcec401dd990405049d2e2f475e2b397779df2519b544b8aab515195282"],
  "win32-x64": ["x86_64-pc-windows-msvc", "windows", "amd64", "win_amd64",
    "https://files.pythonhosted.org/packages/2c/c6/fa760e12a2483469e2bf5058c5faff664acf66cadb4df2ad6205b016a73d/imageio_ffmpeg-0.6.0-py3-none-win_amd64.whl",
    "02fa47c83703c37df6bfe4896aab339013f62bf02c5ebf2dce6da56af04ffc0a"],
  "darwin-x64": ["x86_64-apple-darwin", "darwin", "amd64", "macos-intel",
    "https://files.pythonhosted.org/packages/da/58/87ef68ac83f4c7690961bce288fd8e382bc5f1513860fc7f90a9c1c1c6bf/imageio_ffmpeg-0.6.0-py3-none-macosx_10_9_intel.macosx_10_9_x86_64.whl",
    "9d2baaf867088508d4a3458e61eeb30e945c4ad8016025545f66c4b5aaef0a61"],
  "darwin-arm64": ["aarch64-apple-darwin", "darwin", "arm64", "macos-arm64",
    "https://files.pythonhosted.org/packages/40/5c/f3d8a657d362cc93b81aab8feda487317da5b5d31c0e1fdfd5e986e55d17/imageio_ffmpeg-0.6.0-py3-none-macosx_11_0_arm64.whl",
    "b1ae3173414b5fc5f538a726c4e48ea97edc0d2cdc11f103afee655c463fa742"],
};
const targetTriple = process.env.AMDL_TARGET_TRIPLE || process.env.TAURI_ENV_TARGET_TRIPLE;
const target = targetTriple === "x86_64-pc-windows-gnu" ? [targetTriple, ...targets["win32-x64"].slice(1)] : targetTriple ? Object.values(targets).find(value => value[0] === targetTriple) : targets[os + "-" + arch];
if (!target) throw new Error("No AMDL desktop bundle for " + (targetTriple || os + "/" + arch));
const [triple, goos, goarch, ffmpegPlatform, ffmpegURL, ffmpegSHA] = target;
const suffix = goos === "windows" ? ".exe" : "";
const stageOnly = process.argv.includes("--stage-only");
const generated = stageOnly ? path.join(here, ".cache", "runtime-" + triple) : path.join(here, "src-tauri", "generated");
const git = process.env.AMDL_GIT || "git";
const go = process.env.AMDL_GO || "go";

function run(program, args, cwd, extraEnv = {}, capture = false) {
  const result = spawnSync(program, args, {
    cwd, env: {...process.env, ...extraEnv}, encoding: "utf8",
    stdio: ["ignore", capture ? "pipe" : "inherit", "inherit"],
  });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(program + " failed (" + result.status + ")");
  return result.stdout?.trim() || "";
}
function sha(bytes) { return createHash("sha256").update(bytes).digest("hex"); }
function desktopInitramfs(archive) {
  // Linux initramfs accepts consecutive compressed newc archives. Overlay the
  // tracked init script without rebuilding the pinned, pristine guest payload.
  const align = n => Buffer.alloc((4 - n % 4) % 4);
  const entry = (name, bytes, mode, inode) => {
    const filename = Buffer.from(name + "\0");
    const fields = [inode, mode, 0, 0, 1, 0, bytes.length, 0, 0, 0, 0, filename.length, 0];
    const header = Buffer.from("070701" + fields.map(v => v.toString(16).padStart(8, "0")).join(""));
    return Buffer.concat([header, filename, align(header.length + filename.length), bytes, align(bytes.length)]);
  };
  const overlay = gzipSync(Buffer.concat([
    entry("init", readFileSync(path.join(project, "guest-init.sh")), 0o100755, 1),
    entry("TRAILER!!!", Buffer.alloc(0), 0, 2),
  ]));
  writeFileSync(archive, Buffer.concat([readFileSync(archive), overlay]));
}
async function prepareFFmpeg(pathname, resources) {
  const {unzipSync} = await import("fflate");
  const target = process.env.AMDL_FFMPEG;
  if (target) {
    cpSync(target, pathname);
    cpSync(path.join(project, "ffmpeg-licenses"), path.join(resources, "ffmpeg-licenses"), {recursive:true});
    return;
  }
  const cache = path.join(here, ".cache");
  mkdirSync(cache, {recursive:true});
  const wheel = path.join(cache, ffmpegPlatform + ".whl");
  if (!existsSync(wheel) || sha(readFileSync(wheel)) !== ffmpegSHA) {
    console.log("Downloading FFmpeg for " + ffmpegPlatform);
    const response = await fetch(ffmpegURL, {signal:AbortSignal.timeout(240_000)});
    if (!response.ok) throw new Error("FFmpeg download failed: HTTP " + response.status);
    const raw = Buffer.from(await response.arrayBuffer());
    if (sha(raw) !== ffmpegSHA) throw new Error("FFmpeg checksum mismatch");
    writeFileSync(wheel, raw);
  }
  const entries = unzipSync(readFileSync(wheel), {filter: f =>
    /^imageio_ffmpeg\/binaries\/ffmpeg-/.test(f.name) ||
    (f.name.includes(".dist-info/") && /license/i.test(f.name) && !f.name.endsWith("/"))
  });
  const program = Object.keys(entries).find(name => name.startsWith("imageio_ffmpeg/binaries/ffmpeg-"));
  if (!program) throw new Error("FFmpeg binary missing from downloaded wheel");
  writeFileSync(pathname, entries[program], {mode:0o755});
  const licenses = path.join(resources, "ffmpeg-licenses");
  mkdirSync(licenses, {recursive:true});
  for (const [name, bytes] of Object.entries(entries)) {
    if (name.includes(".dist-info/")) writeFileSync(path.join(licenses, path.basename(name)), bytes);
  }
}
const statDir = p => existsSync(p) && statSync(p).isDirectory();

async function main() {
  if (goos === "windows" && process.env.AMDL_WINDOWS_BASE) {
    const {stageWindows} = await import("./stage-windows.mjs");
    await stageWindows(process.env.AMDL_WINDOWS_BASE, generated, triple);
    return;
  }
  const build = mkdtempSync(path.join(here, ".desktop-build-"));
  const checkout = mkdtempSync(path.join(tmpdir(), "amdl-upstream-"));
  const resources = path.join(build, "runtime");
  const bin = path.join(resources, "bin");
  const file = name => path.join(bin, name + suffix);
  const env = {GOOS: goos, GOARCH: goarch, CGO_ENABLED: "0", GOTOOLCHAIN: "local", GOWORK:"off"};
  try {
    mkdirSync(resources, {recursive:true});
    mkdirSync(bin, {recursive:true});
    cpSync(path.join(project, "static"), path.join(resources, "static"), {recursive:true});
    cpSync(path.join(here, "assets", "wrapper"), path.join(resources, "wrapper"), {recursive:true});
    desktopInitramfs(path.join(resources, "wrapper", "wrapper-initramfs.cpio.gz"));
    for (const name of ["catalog.go","catalog_plan.go","config.default.yaml","amdl-track-events.patch"]) {
      cpSync(path.join(project, name), path.join(resources, name));
    }
    const autoQemu = path.join(project, "container-runtime", "qemu");
    const qemu = process.env.AMDL_QEMU_BUNDLE || (goos === "linux" && statDir(autoQemu) ? autoQemu : "");
    if (qemu) cpSync(qemu, path.join(resources, "wrapper", "qemu"), {
      recursive:true, verbatimSymlinks:true,
      // Some distro packages link their documentation to packages that are not bundled.
      filter: source => existsSync(source),
    });

    const upstreamLocal = path.join(workspace,"work","apple-music-downloader");
    const upstream = process.env.AMDL_UPSTREAM || (existsSync(path.join(upstreamLocal,".git")) ? upstreamLocal :
      "https://github.com/zhaarey/apple-music-downloader.git");
    run(git, ["init","-q"], checkout);
    run(git, ["fetch","-q","--depth=1",upstream,upstreamCommit], checkout, {GIT_TERMINAL_PROMPT:"0"});
    run(git, ["checkout","-q","--detach","FETCH_HEAD"], checkout);
    if (run(git, ["rev-parse","HEAD"], checkout, {}, true) !== upstreamCommit) throw new Error("unexpected AMDL commit");
    run(git, ["apply",path.join(project,"amdl-track-events.patch")], checkout);
    const catalog = path.join(checkout,"cmd","amdl-web-catalog");
    mkdirSync(catalog, {recursive:true});
    for (const name of ["catalog.go","catalog_plan.go"]) cpSync(path.join(project,name),path.join(catalog,name));

    const common = ["build","-mod=readonly","-trimpath","-buildvcs=false"];

    run(go,[...common,"-ldflags","-X amdl/internal/version.Version="+upstreamVersion+" -X amdl/internal/version.Commit="+upstreamCommit,"-o",file("amdl"),"."],checkout,env);
    run(go,[...common,"-o",file("amdl-catalog"),"./cmd/amdl-web-catalog"],checkout,env);
    await prepareFFmpeg(file("ffmpeg"), resources);
    mkdirSync(path.dirname(generated), {recursive:true});
    rmSync(generated,{recursive:true,force:true});
    renameSync(build,generated);
    console.log("Prepared AMDL desktop resources for " + triple);
  } finally {
    rmSync(checkout,{recursive:true,force:true});
    rmSync(build,{recursive:true,force:true});
  }
}
await main();
