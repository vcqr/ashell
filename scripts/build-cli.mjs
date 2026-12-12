/**
 * 构建 ashell-cli 并放进 src-tauri/binaries/ashell-cli-<triple>[.exe]。
 *
 * 说明：桌面安装包已不再随带 ashell-cli（避免重复打包 server 栈导致体积膨胀；
 * 获取渠道为 Release 独立压缩包 / Docker 镜像 / cargo install，见 README）。
 * 本脚本仅作开发期便捷构建入口，产物同时落在 target/<target>/release/ 下。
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
  // 独立 target 目录：server 特性组合与桌面构建共用 target 会互相覆写产物，
  // 造成桌面链接 LNK1181（CI beta 构建实测复现）
  "--target-dir",
  "target-cli",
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
const built = path.join(root, "src-tauri", "target-cli", target, "release", `ashell-cli${ext}`);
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
