/**
 * ashell-cli 二进制新鲜度守卫（挂在 tauri.conf.json 的 beforeDevCommand）。
 *
 * 背景：tauri-build 在 build.rs 里校验 bundle.externalBin 指向的文件存在，
 * 缺失时任何带 desktop feature 的 cargo 命令都会失败——`tauri dev` 启动前
 * 必须保证 src-tauri/binaries/ashell-cli-<host triple> 存在。
 *
 * 行为：CLI 源码（src-tauri/src + Cargo.toml/lock）比二进制新，或二进制缺失时
 * 执行 node scripts/build-cli.mjs 重建，否则直接放行（无感知）。
 *
 * 注意：裸跑 `cargo test` / `cargo clippy` 不经过本守卫，二进制缺失时同样会失败，
 * 先手动执行 `npm run cli:build`（CI 里由占位文件顶替）。
 */
import { execSync, spawnSync } from "child_process";
import fs from "fs";
import path from "path";
import { fileURLToPath } from "url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const tag = "[cli-guard]";

/** 递归取目录内最新 mtime（毫秒）；空/缺失返回 0 */
function newestMtime(dir) {
  let newest = 0;
  for (const entry of fs.existsSync(dir) ? fs.readdirSync(dir, { withFileTypes: true }) : []) {
    const p = path.join(dir, entry.name);
    const m = entry.isDirectory() ? newestMtime(p) : fs.statSync(p).mtimeMs;
    if (m > newest) newest = m;
  }
  return newest;
}

let triple;
try {
  triple = /host: (\S+)/.exec(execSync("rustc -vV").toString())?.[1];
} catch {
  triple = undefined;
}
if (!triple) {
  console.error(`${tag} 无法确定 rustc host 三元组，跳过检查`);
  process.exit(0);
}

const ext = process.platform === "win32" ? ".exe" : "";
const binary = path.join(root, "src-tauri", "binaries", `ashell-cli-${triple}${ext}`);

// 源码 + 依赖清单（依赖变更也会影响产物）；target/ 与 binaries/ 不参与
const srcNewest = Math.max(
  newestMtime(path.join(root, "src-tauri", "src")),
  fs.statSync(path.join(root, "src-tauri", "Cargo.toml")).mtimeMs,
  fs.existsSync(path.join(root, "src-tauri", "Cargo.lock"))
    ? fs.statSync(path.join(root, "src-tauri", "Cargo.lock")).mtimeMs
    : 0,
);

const binMtime = fs.existsSync(binary) ? fs.statSync(binary).mtimeMs : 0;
if (binMtime >= srcNewest) {
  console.log(`${tag} ashell-cli 二进制已是最新，跳过重建`);
  process.exit(0);
}

console.log(
  `${tag} ashell-cli 二进制${binMtime === 0 ? "缺失" : "过旧（比 src-tauri 源码旧）"}，重建中...`,
);
const res = spawnSync("node", [path.join(root, "scripts", "build-cli.mjs")], {
  cwd: root,
  stdio: "inherit",
});
process.exit(res.status ?? 1);
