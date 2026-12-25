/**
 * 命令历史与输入建议的隐私过滤（纯函数，不依赖 Vue / xterm）。
 *
 * 两条原则：
 * - 密码提示处输入的内容永远不是 shell 命令，不能进历史或首词学习；
 * - 命令行里内嵌的密码 / Token / 私钥参数整条不记录（不打码后入库，避免补全出错误命令）。
 * 宁可漏掉一条建议，也不把凭据写进 localStorage 或备份。
 */

export const MAX_HISTORY_COMMAND_LENGTH = 2048
export const MAX_STORED_HISTORY = 500

/** 去掉 ANSI/OSC 序列，供基于屏幕文本的提示判断兜底（xterm buffer 通常已剥离）。 */
export function stripTerminalSequences(text: string): string {
  return text
    .replace(/\x1b[\]PX^_][^\u0007\u001b\u009c]*(?:\u0007|\u001b\\|\u009c)?/g, "")
    .replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, "")
    .replace(/\x1b[ -/]*[@-~]?/g, "")
}

const PASSWORD_WORD =
  "(?:password|passwd|passphrase|passcode|contraseña|mot\\s+de\\s+passe|passwort|senha|пароль|密码|口令)"

/** 密码提示主体：password / password for xxx / password (user@host) 后接冒号 */
const PASSWORD_COLON_RE = new RegExp(
  `(?:${PASSWORD_WORD})(?:[ \\t]+(?:for[ \\t]+)?[^:：\\n]{0,200})?[ \\t]*[:：][\\s\\S]*$`,
  "i",
)

/** 尚未打印冒号或短提示无冒号的形态：Password / Enter password / (current) UNIX password */
const PASSWORD_BARE_RE = new RegExp(
  `^\\s*(?:\\([^)\\n]{1,20}\\)\\s*)?(?:enter[ \\t]+|please[ \\t]+enter[ \\t]+)?` +
    `(?:current[ \\t]+|new[ \\t]+|old[ \\t]+|confirm[ \\t]+|verify[ \\t]+|retype[ \\t]+(?:new[ \\t]+)?|re-enter[ \\t]+)*` +
    `(?:unix[ \\t]+|sudo[ \\t]+)?${PASSWORD_WORD}[ \\t]*$`,
  "i",
)

const SUDO_ANCHOR_RE = /^\s*\[sudo[^\]]*\]/i
const SUDO_ANCHOR_PW_RE = new RegExp(PASSWORD_WORD, "i")

// URL userinfo（https://user:pass@host、postgres://...、mysql://... 等）
const URL_USERINFO_RE = /\b[a-z][a-z0-9+.-]*:\/\/[^/\s:@]+:[^/\s@]+@/i

// 取值型敏感长选项（--ftp-password、--client-secret、--auth-token 等）。
// 要求选项最后一段就是敏感词，避免误伤 --password-file / --password-stdin（凭据不在命令行里）。
const SECRET_LONG_FLAG_RE =
  /(?:^|[\s"'(])--(?:[\w-]*-)?(?:password|passwd|passphrase|pass|token|api[-_]?key|secret(?:[-_]key)?|private[-_]key|auth[-_]token)(?:=|[ \t]+)(?![ \t]*["']?\$)\S+/i

// key=value 扫描不直接吃 value（避免 --from-literal=password=xxx 的外层匹配吞掉内层键），
// 逐个 '=' 向前取完整键名再交给 isSecretKeyName 按词边界判定。

const AUTH_HEADER_RE =
  /(?:authorization|proxy-authorization)\s*:\s*(?:bearer|basic|token)\s+\S+|(?:x-api-key|api-key)\s*:\s*\S+/i

const PRIVATE_KEY_BLOCK_RE = /-----BEGIN (?:OPENSSH |RSA |EC |DSA |PGP )?PRIVATE KEY(?: BLOCK)?-----/

// SQL / Redis 改密语句（防交互式 SQL/Redis 会话里的改密语句被当命令学习）
const SQL_SET_PASSWORD_RE =
  /\b(?:alter\s+user|create\s+user)\b[\s\S]{0,200}?\b(?:identified\s+by|password)\b|\bset\s+password\b|\bidentified\s+by\s*['"]?\S/i
const REDIS_PASSWORD_RE = /\b(?:requirepass|masterauth)\s+(?![ \t]*["']?\$)\S+/i

// echo/printf 经管道或 here-string 喂给密码 stdin 入口（明文就在命令行里）
const STDIN_SECRET_PIPE_RE =
  /\b(?:echo|printf)\b[^|\n]*(?:\||<<<)[\s\S]*?(?:\bsudo\b[^\n|]*(?:\s-S\b|--stdin\b)|\b(?:docker|podman)\s+login\b[^\n|]*--password-stdin\b|\bgh\s+auth\s+login\b[^\n|]*--with-token\b)|\bsudo\b[^\n]*(?:-S|--stdin)\b[^\n]*<<<[^\n]+/i

const MYSQL_CLIENT_NAMES = new Set([
  "mysql",
  "mariadb",
  "mysqldump",
  "mariadb-dump",
  "mysqladmin",
  "mariadb-admin",
  "mysqlshow",
  "mariadb-show",
  "mysqlpump",
])

/** 轻量命令行分词：处理单双引号与反斜杠，够用于选项/值配对判断（非完整 shell AST）。 */
export function tokenizeCommandLine(input: string): string[] {
  const tokens: string[] = []
  let current = ""
  let quote: "'" | '"' | null = null
  let escaped = false
  let hasToken = false

  for (let i = 0; i < input.length; i++) {
    const ch = input[i] ?? ""
    if (escaped) {
      current += ch
      escaped = false
      hasToken = true
      continue
    }
    if (ch === "\\" && quote !== "'") {
      escaped = true
      hasToken = true
      continue
    }
    if (quote) {
      if (ch === quote) quote = null
      else current += ch
      hasToken = true
      continue
    }
    if (ch === "'" || ch === '"') {
      quote = ch
      hasToken = true
      continue
    }
    if (/\s/.test(ch)) {
      if (hasToken) {
        tokens.push(current)
        current = ""
        hasToken = false
      }
      continue
    }
    current += ch
    hasToken = true
  }
  if (escaped) current += "\\"
  if (hasToken) tokens.push(current)
  return tokens
}

function basenameOf(token: string): string {
  const parts = token.split(/[\\/]/)
  return (parts[parts.length - 1] ?? "").toLowerCase()
}

/** 值是纯 $VAR / ${VAR} 引用时不含明文密码，无需整条过滤。 */
function isVariableReference(value: string): boolean {
  return /^\$(?:\{[A-Za-z_][A-Za-z0-9_]*\}|[A-Za-z_][A-Za-z0-9_]*)$/.test(value)
}

function isSecretKeyName(key: string): boolean {
  const k = key.toLowerCase()
  if (k === "pgpassword" || k === "mysql_pwd" || k === "sshpass" || k === "rediscli_auth") {
    return true
  }
  if (
    /password|passwd|passphrase|secret|api_?key|private_?key|access_?key/.test(k)
  ) {
    return true
  }
  // token 按词边界或 camelCase 结尾匹配（_authToken / authToken / access-token 可中，TOKENIZERS_* 不中）
  return /(?:^|[_-])token(?:$|[_-])|token$/i.test(key)
}

function hasSecretKeyValue(cmd: string): boolean {
  for (let eq = cmd.indexOf("="); eq !== -1; eq = cmd.indexOf("=", eq + 1)) {
    let start = eq
    while (start > 0 && /[A-Za-z0-9_-]/.test(cmd[start - 1] ?? "")) start--
    const key = cmd.slice(start, eq)
    if (!key || !isSecretKeyName(key)) continue
    const value = cmd.slice(eq + 1).replace(/^[ \t"']*/, "")
    if (value.startsWith("$")) continue
    return true
  }
  return false
}

/** user:pass / user,pass 形式的凭据里，密码字段是否为非空明文（$VAR 引用不算明文）。 */
function credentialFieldHasSecret(value: string, separator: string): boolean {
  const idx = value.indexOf(separator)
  if (idx < 0) return false
  const secretPart = value.slice(idx + separator.length)
  return secretPart.length > 0 && !secretPart.startsWith("$")
}

/** 判断短选项是否带非变量引用的内嵌值：-pSECRET / -p SECRET。 */
function hasInlineShortOptionValue(tokens: string[], flag: string): boolean {
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i] ?? ""
    if (token === flag) {
      const next = tokens[i + 1]
      if (next !== undefined && !isVariableReference(next)) return true
    } else if (
      token.startsWith(flag) &&
      !token.startsWith("--") &&
      token.length > flag.length
    ) {
      const attached = token.slice(flag.length)
      if (!isVariableReference(attached)) return true
    }
  }
  return false
}

/**
 * 命令本身是否内嵌了密码 / Token / 密钥等敏感明文。
 * 命中后整条命令不进入建议历史与首词学习；`sudo ls`、`ssh user@host`、
 * `docker run -p 8080:80`、`mysql -u root -p`（不带内嵌值）均不算含密命令。
 */
export function isSensitiveCommand(raw: string): boolean {
  const cmd = stripTerminalSequences(raw).trim()
  if (!cmd) return false

  if (
    URL_USERINFO_RE.test(cmd) ||
    SECRET_LONG_FLAG_RE.test(cmd) ||
    hasSecretKeyValue(cmd) ||
    AUTH_HEADER_RE.test(cmd) ||
    PRIVATE_KEY_BLOCK_RE.test(cmd) ||
    SQL_SET_PASSWORD_RE.test(cmd) ||
    REDIS_PASSWORD_RE.test(cmd) ||
    STDIN_SECRET_PIPE_RE.test(cmd)
  ) {
    return true
  }

  const tokens = tokenizeCommandLine(cmd)
  const names = new Set(tokens.map(basenameOf))

  // sshpass -p 密码（-p 后无值则报错，存在下一 token 即为其密码参数）
  if (names.has("sshpass") && hasInlineShortOptionValue(tokens, "-p")) return true

  // mysql 的 -p 只有紧跟值（-pSECRET）才是密码参数；`-p` 单独出现或 `-p db`
  // （中间有空格时 mysql 把下一个 token 当库名）都会在随后交互式询问密码，
  // 命令本身不含明文，保留命令并交给密码提示层拦截后续输入。
  for (const name of names) {
    if (!MYSQL_CLIENT_NAMES.has(name)) continue
    for (const token of tokens) {
      if (token.startsWith("-p") && !token.startsWith("--") && token.length > 2) {
        const attached = token.slice(2)
        if (!isVariableReference(attached)) {
          return true
        }
      }
    }
  }

  // docker/podman login -p / --password；注意只在 login 子命令之后匹配 -p，
  // 绝不能把 `docker run -p 8080:80` 的端口映射误判为密码。
  if (names.has("docker") || names.has("podman")) {
    const loginIdx = tokens.findIndex((t) => t === "login")
    if (loginIdx >= 0 && hasInlineShortOptionValue(tokens.slice(loginIdx + 1), "-p")) {
      return true
    }
  }

  // redis-cli -a 密码
  if (names.has("redis-cli") && hasInlineShortOptionValue(tokens, "-a")) return true

  // htpasswd -b（batch）把新密码作为位置参数放在命令行
  if (names.has("htpasswd")) {
    for (const token of tokens) {
      if (token.startsWith("-") && !token.startsWith("--") && token.slice(1).includes("b")) {
        return true
      }
    }
  }

  // curl/wget -u user:pass（-u user 无冒号表示稍后交互输入密码，命令本身不含明文）
  if (names.has("curl") || names.has("wget") || names.has("wget2")) {
    for (let i = 0; i < tokens.length; i++) {
      const token = tokens[i] ?? ""
      let value: string | undefined
      if (token === "-u" || token === "--user" || token === "--proxy-user") {
        value = tokens[i + 1]
      } else if (token.startsWith("--user=")) {
        value = token.slice("--user=".length)
      } else if (token.startsWith("--proxy-user=")) {
        value = token.slice("--proxy-user=".length)
      } else if (token.startsWith("-u") && !token.startsWith("--") && token.length > 2) {
        value = token.slice(2)
      }
      if (value && credentialFieldHasSecret(value, ":")) return true
    }
  }

  // lftp -u user,pass
  if (names.has("lftp")) {
    for (let i = 0; i < tokens.length; i++) {
      const token = tokens[i] ?? ""
      const value =
        token === "-u"
          ? tokens[i + 1]
          : token.startsWith("-u") && token.length > 2
            ? token.slice(2)
            : undefined
      if (
        value &&
        (credentialFieldHasSecret(value, ",") || credentialFieldHasSecret(value, ":"))
      ) {
        return true
      }
    }
  }

  // smbclient -U user%pass
  if (names.has("smbclient")) {
    for (let i = 0; i < tokens.length; i++) {
      const token = tokens[i] ?? ""
      const value =
        token === "-U" || token === "--user"
          ? tokens[i + 1]
          : token.startsWith("-U") && token.length > 2
            ? token.slice(2)
            : undefined
      if (value && !isVariableReference(value) && value.includes("%")) return true
    }
  }

  return false
}

interface PromptMatch {
  /** 分隔空白结束后、命令首字符在 lastLine 中的下标 */
  bodyStart: number
  /** 提示符与命令之间的分隔空白 */
  separator: string
}

/** 在逻辑行里定位 shell 提示符边界（Unix $/#/%/❯/➜、PowerShell、cmd）。 */
function locateShellPrompt(text: string): PromptMatch | null {
  // Unix 风格：找最左侧后接空白且后面还有内容的提示符尾字符。
  // `$ ls` / `user@host:~$ ls`（前面是非空白）与 `~/dir ❯ ls`（箭头前有空格）都支持。
  const unixRe = /(?:^|\S)?([\$#%❯➜])([ \t]+)(\S[\s\S]*)$/
  const unix = unixRe.exec(text)
  if (unix) {
    const full = unix[0] ?? ""
    const cmd = unix[3] ?? ""
    const separator = unix[2] ?? ""
    return {
      // group3 一直到行尾，倒推即命令首字符下标（与可选前导字符是否消费无关）
      bodyStart: unix.index + full.length - cmd.length,
      separator,
    }
  }

  // PowerShell：PS C:\Users\x> cmd / PS ~> cmd
  const ps = /(?:^|\s)PS[ \t]+[^>\r\n]*>([ \t]*)/.exec(text)
  if (ps) {
    const separator = ps[1] ?? ""
    return {
      bodyStart: ps.index + (ps[0]?.length ?? 0),
      separator,
    }
  }

  // cmd：C:\Users\x>dir 或 C:\Users\x> dir
  const cm = /[A-Za-z]:[\\/][^>\r\n]*>([ \t]*)/.exec(text)
  if (cm) {
    const separator = cm[1] ?? ""
    return {
      bodyStart: cm.index + (cm[0]?.length ?? 0),
      separator,
    }
  }

  return null
}

/**
 * 从 xterm 逻辑行剥离 shell 提示符，取出实际输入的命令。
 * 找不到明确 shell 提示符、命令为空或带前导空格（HISTCONTROL=ignorespace 惯例）时返回 ""。
 */
export function extractShellCommandFromLine(line: string): string {
  const clean = stripTerminalSequences(line)
  const lastLine = clean.slice(Math.max(clean.lastIndexOf("\n"), clean.lastIndexOf("\r")) + 1)
  const m = locateShellPrompt(lastLine)
  if (!m) return ""
  // 提示符惯例只带一个分隔空格；多出空白视为用户输入的前导空格，不学
  if (m.separator.length > 1) return ""
  const command = lastLine.slice(m.bodyStart).trim()
  return command
}

/**
 * 当前光标行是否处于密码/口令提示处（不是普通 shell 命令行）。
 * 用于在密码提示期间抑制建议弹窗、丢弃候选输入。
 */
export function isPasswordPromptLine(line: string): boolean {
  const clean = stripTerminalSequences(line)
  const lastLine = clean.slice(Math.max(clean.lastIndexOf("\n"), clean.lastIndexOf("\r")) + 1)
  if (!lastLine.trim()) return false

  // [sudo] ... 官方锚定提示，即使提示里含路径/符号也优先识别
  if (SUDO_ANCHOR_RE.test(lastLine) && SUDO_ANCHOR_PW_RE.test(lastLine)) {
    return true
  }

  // 已经在 shell 提示符后输入了一条具体命令（如 `grep password a.txt`、`echo password:`），
  // 不能把命令参数当成密码提示。
  if (extractShellCommandFromLine(lastLine)) return false

  return PASSWORD_COLON_RE.test(lastLine) || PASSWORD_BARE_RE.test(lastLine)
}

/**
 * 回显校验：候选命令是否真的出现在当前逻辑行末尾（即终端确实回显了这些字符）。
 * 密码提示处 ECHO 关闭时，终端行始终停在提示符冒号处，endsWith 候选不成立 → 不学习。
 */
export function lineEchoesCandidate(lineText: string, candidate: string): boolean {
  const clean = stripTerminalSequences(lineText).replace(/[ \t]+$/g, "")
  const cmd = candidate.trim()
  if (!cmd || isSensitiveCommand(cmd) || isPasswordPromptLine(clean)) return false

  const pos = clean.length - cmd.length
  // 必须带提示符前缀（pos > 0）：整行恰好等于候选串时无法区分是输入回显还是提示符本身
  if (pos <= 0 || clean.slice(pos) !== cmd) return false

  // 往前跳过候选串前的空白后，必须是 shell 提示符尾字符；排除 `Token: 值` / `Password: 值`
  // 这类冒号结尾的程序交互提示（即使对方开了回显也不把应答当 shell 命令学习）。
  let i = pos - 1
  while (i >= 0 && (clean[i] === " " || clean[i] === "\t")) i--
  if (i < 0) return false
  return /[$#%❯➜>)]/u.test(clean[i] ?? "")
}

/**
 * 是否允许写入建议历史（同时约束存储、恢复和导出）。
 * 前导空格按 shell ignorespace 惯例跳过。
 */
export function isCommandSafeForHistory(cmd: string): boolean {
  if (!cmd || cmd.startsWith(" ")) return false
  const trimmed = cmd.trim()
  if (!trimmed || trimmed.length > MAX_HISTORY_COMMAND_LENGTH) return false
  // 注意：这里只校验命令内容，不再调用 isPasswordPromptLine——`passwd` 等本身就是合法命令名，
  // 密码提示识别只作用于包含提示符的完整屏幕行。
  if (isSensitiveCommand(trimmed)) return false
  return true
}

/**
 * 清洗历史数组（localStorage 读取 / 备份恢复）：剔除空串、非字符串、前导空格与含密命令，
 * 去重保留最近一次并限制最多 MAX_STORED_HISTORY 条。
 */
export function sanitizeCommandHistory(input: unknown): string[] {
  if (!Array.isArray(input)) return []
  const result: string[] = []
  const seen = new Set<string>()

  for (let i = input.length - 1; i >= 0 && result.length < MAX_STORED_HISTORY; i--) {
    const item = input[i]
    if (typeof item !== "string" || !isCommandSafeForHistory(item)) continue
    const trimmed = item.trim()
    if (seen.has(trimmed)) continue
    seen.add(trimmed)
    result.push(trimmed)
  }

  return result.reverse()
}
