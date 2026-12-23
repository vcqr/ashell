# AGENTS.md

## Git 工作流约定

- **推送规则：每次 `git push` 必须同时推送到两个远端平台**：
  - `origin` — GitHub（git@github.com:vcqr/ashell.git）
  - `gitee` — Gitee（git@gitee.com:vcqr/ashell.git）
- 即：`git push origin main && git push gitee main`（或 `git push --all` 覆盖两远端时逐个确认都成功）。两个远端任一失败都要报告，不允许只推其一。
- 提交说明使用中文，遵循 `feat: / fix: / chore:` 前缀的既有风格。
- 提交说明要简介明了，长度控制在 10-30 个字（不含前缀），一句话说清改动即可，不在正文里展开细节。

## 测试与验证约定

- **建议用户做命令类测试时，必须建议 Docker 容器沙箱**，不要建议在宿主机上跑（引号 / 转义 / 符号转义出错时危险命令可能造成不可逆破坏）。
- **自己执行端到端验证同样优先用 Docker 沙箱**：起一次性容器（`docker run -d --rm ...`，退出自动清理）跑 sshd，agent 与 SSH 目标都放在容器里；服务可用隔离 HOME 的 `ashell-cli serve`。
- 沙箱内才允许跑危险命令护栏的测试（如 `rm -rf` 类）。宿主机上绝不做这类破坏性测试。
- 容器映射端口只绑回环（`-p 127.0.0.1:<port>:22`），测试结束主动清理容器与临时数据目录。
- 沙箱不可用（无 docker）时才退回宿主机，且只用只读 / 明确无害的命令与隔离目录，并向用户说明未在沙箱中验证。
