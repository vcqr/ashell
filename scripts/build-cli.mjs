/**
 * 构建 ashell-cli 并放进 src-tauri/binaries/ashell-cli-<triple>[.exe]。
 *
 * 背景：tauri 的 bundle.externalBin 按「<name>-<target triple>」查找 sidecar，
 * 且 tauri-build 在 build.rs 里校验这些文件存在——缺失时任何带 desktop feature
 * 的 cargo 命令（tauri dev/build、cargo test、clippy）都会直接失败。
 *
 * 用法：
 *   node scripts/build-cli.mjs                      # 本机 host 三元组
 *   node scripts/build-cli.mjs --target <triple>    # 指定目标（交叉编译）
 *   ASHELL_CLI_TARGET=<triple> node scripts/build-cli.mjs
 *
 * 环境变量是给 CI 用的：beforeBuildCommand 拿不到 tauri-action 传的 --target，
 * 由 workflow 注入 ASHELL_CLI_TARGET 保证产物三元组与打包目标一致。
 */
import { execSync, spawnSync } from "child_process";
import fs from "fs";
import path from "path";
import { fileURLToPath } from "url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const tag = "[build-cli]";

function hostTriple() {
  const info = execSync("rustc -vV").toString();
  const m = /host: (\S+)/.exec(info);
  if (!m) throw new Error("无法确定 rustc host 三元组");
  return m[1];
}

const args = process.argv.slice(2);
const ti = args.indexOf("--target");
const target = ti >= 0 ? args[ti + 1] : process.env.ASHELL_CLI_TARGET || hostTriple();
if (!target) {
  console.error(`${tag} --target 需要参数`);
  process.exit(2);
}

// CLI 只依赖纯 Rust 业务层 + clap/rust-mcp-sdk，走 server 特性组合（不拉 tauri）
const cargoArgs = [
  "build",
  "--release",
  "--bin",
  "ashell-cli",
  "--no-default-features",
  "--features",
  "server",
  "--target",
  target,
];

console.log(`${tag} cargo ${cargoArgs.join(" ")}`);
const res = spawnSync("cargo", cargoArgs, {
  cwd: path.join(root, "src-tauri"),
  stdio: "inherit",
  shell: process.platform === "win32",
});
if (res.status !== 0) {
  console.error(`${tag} 构建失败`);
  process.exit(res.status ?? 1);
}

const ext = target.includes("windows") ? ".exe" : "";
const built = path.join(root, "src-tauri", "target", target, "release", `ashell-cli${ext}`);
if (!fs.existsSync(built)) {
  console.error(`${tag} 未找到产物：${built}`);
  process.exit(1);
}

const outDir = path.join(root, "src-tauri", "binaries");
fs.mkdirSync(outDir, { recursive: true });
const dest = path.join(outDir, `ashell-cli-${target}${ext}`);
fs.copyFileSync(built, dest);
fs.chmodSync(dest, 0o755);
console.log(`${tag} 已就绪 ${path.relative(root, dest)}`);
