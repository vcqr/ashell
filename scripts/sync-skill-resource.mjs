/**
 * 把 skills/ashell-cli/SKILL.md 同步到 src-tauri/resources/agent/skills/，
 * 供 tauri bundle.resources 打进安装包——安装目录内为实体文件（非二进制嵌入）。
 * 挂在 beforeDevCommand / beforeBuildCommand；产物目录不入 git。
 */
import fs from "fs";
import path from "path";
import { fileURLToPath } from "url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const src = path.join(root, "skills", "ashell-cli", "SKILL.md");
const destDir = path.join(root, "src-tauri", "resources", "agent", "skills", "ashell-cli");
const dest = path.join(destDir, "SKILL.md");

fs.mkdirSync(destDir, { recursive: true });
fs.copyFileSync(src, dest);
console.log(`[sync-skill] ${path.relative(root, src)} → ${path.relative(root, dest)}`);
