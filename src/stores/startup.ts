import { defineStore } from "pinia"
import { ref, watch } from "vue"
import { isWeb } from "@/utils/platform"
import { listWslDistros } from "@/api/local"

/** 启动行为偏好。 */
export interface StartupConfig {
  /** 应用启动后是否自动打开一个本地 PTY tab（前提：tab 持久化里没有恢复任何 tab）。 */
  openLocalOnStart: boolean
  /** 默认 shell；空串视为 'auto'，由后端按平台选择（Win→PowerShell，Unix→$SHELL）。 */
  defaultShell: string
  /** 启动命令覆盖（整条命令行含参数，如 `pwsh.exe -NoLogo -NoProfile`）；
   *  空串 = 跟随 defaultShell 的平台默认解析。设置→启动 里查看与编辑。 */
  shellCommand: string
  /** 是否记住上次打开的 tab；关闭时启动不恢复，且关闭后会清空已落盘的 tab 记录。 */
  restoreTabs: boolean
  /** 恢复记住的 tab 时是否自动重连；关闭时仅恢复骨架，等用户手动重连。 */
  autoConnectRememberedTabs: boolean
  /** 是否启用 AI 助手；关闭时启动不加载 AI 助手，相关入口一并隐藏。 */
  aiAssistantEnabled: boolean
  /** 本地终端初始命令：每个新建本地终端 tab 连接就绪后自动执行一次；空串不执行。 */
  localInitCommand: string
  /** 本地文件抽屉目录跟随：开启后抽屉自动跳到当前终端上报的工作目录。 */
  cwdFollowEnabled: boolean
  /** SFTP 远程栏目录跟随：开启后远程栏随 SSH 终端上报的 cwd 跳动（cwd 上报在终端连接时启用）。 */
  sftpCwdFollowEnabled: boolean
}

const STORAGE_KEY = "ashell:startup-config"

const DEFAULT_CONFIG: StartupConfig = {
  openLocalOnStart: false,
  defaultShell: "auto",
  shellCommand: "",
  restoreTabs: true,
  // Web 形态浏览器刷新即断连，默认恢复 Tab 后自动重连以还原工作现场；
  // 桌面端会话随窗口存活，保持手动重连默认
  autoConnectRememberedTabs: isWeb,
  aiAssistantEnabled: true,
  localInitCommand: "",
  cwdFollowEnabled: false,
  sftpCwdFollowEnabled: false,
}

/** 迁移：旧的按钮级开关（ashell:sftp-cwd-follow）迁为设置项；新配置落盘后此键不再被读取 */
function loadLegacySftpFollow(): boolean {
  if (typeof localStorage === "undefined") return false;
  return localStorage.getItem("ashell:sftp-cwd-follow") === "1";
}

function loadConfig(): StartupConfig {
  if (typeof localStorage === "undefined") return { ...DEFAULT_CONFIG }
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return { ...DEFAULT_CONFIG }
    const parsed = JSON.parse(raw) as Partial<StartupConfig>
    return {
      openLocalOnStart:
        typeof parsed.openLocalOnStart === "boolean"
          ? parsed.openLocalOnStart
          : DEFAULT_CONFIG.openLocalOnStart,
      defaultShell:
        typeof parsed.defaultShell === "string" && parsed.defaultShell
          ? parsed.defaultShell
          : DEFAULT_CONFIG.defaultShell,
      shellCommand:
        typeof parsed.shellCommand === "string"
          ? parsed.shellCommand
          : DEFAULT_CONFIG.shellCommand,
      restoreTabs:
        typeof parsed.restoreTabs === "boolean"
          ? parsed.restoreTabs
          : DEFAULT_CONFIG.restoreTabs,
      autoConnectRememberedTabs:
        typeof parsed.autoConnectRememberedTabs === "boolean"
          ? parsed.autoConnectRememberedTabs
          : DEFAULT_CONFIG.autoConnectRememberedTabs,
      aiAssistantEnabled:
        typeof parsed.aiAssistantEnabled === "boolean"
          ? parsed.aiAssistantEnabled
          : DEFAULT_CONFIG.aiAssistantEnabled,
      localInitCommand:
        typeof parsed.localInitCommand === "string"
          ? parsed.localInitCommand
          : DEFAULT_CONFIG.localInitCommand,
      cwdFollowEnabled:
        typeof parsed.cwdFollowEnabled === "boolean"
          ? parsed.cwdFollowEnabled
          : DEFAULT_CONFIG.cwdFollowEnabled,
      sftpCwdFollowEnabled:
        typeof parsed.sftpCwdFollowEnabled === "boolean"
          ? parsed.sftpCwdFollowEnabled
          : loadLegacySftpFollow(),
    }
  } catch {
    return { ...DEFAULT_CONFIG }
  }
}

/** 平台候选 shell；与后端 service::local_pty::resolve_command 的分支保持一致。 */
export interface ShellOption {
  label: string
  value: string
  description?: string
  /** 菜单展示用图标：图标库（assets/icons-default 派生）文件名；缺省回退终端图标 */
  icon?: string
}

/** WSL 发行版名 → 内置图标库文件名（assets/icons-default 已有素材）。 */
function wslIconForDistro(name: string): string {
  const n = name.toLowerCase()
  if (n.includes("ubuntu")) return "ubuntu.svg"
  if (n.includes("debian")) return "debian.svg"
  if (n.includes("alpine")) return "alpine.svg"
  if (n.includes("centos")) return "centos.svg"
  if (n.includes("alma")) return "alma.svg"
  if (n.includes("rocky")) return "rocky.svg"
  if (n.includes("redhat") || n.includes("rhel")) return "redhat.svg"
  return "linux.svg"
}

export function shellOptionsForPlatform(
  wslDistros: readonly string[] = [],
): ShellOption[] {
  const platform =
    typeof navigator !== "undefined" ? (navigator.platform || "") : ""
  const isWin = /Win/i.test(platform)
  const isMac = /Mac/i.test(platform)
  if (isWin) {
    return [
      // auto = 系统默认 shell，用平台 logo 与显式指定的 shell 区分
      { label: "Auto (PowerShell → cmd)", value: "auto", icon: "windows.svg" },
      { label: "PowerShell", value: "powershell", icon: "powershell.svg" },
      // pwsh 与 powershell 同源，共用一个 logo
      { label: "PowerShell 7 (pwsh)", value: "pwsh", icon: "powershell.svg" },
      { label: "Command Prompt (cmd)", value: "cmd", icon: "cmd.svg" },
      { label: "Git Bash", value: "git-bash", icon: "git.svg" },
      // 自动扫描到的本机 WSL 发行版（value = wsl:<name>，后端解析为 wsl.exe -d <name> --cd ~）
      ...wslDistros.map((name) => ({
        label: `${name} (WSL)`,
        value: `wsl:${name}`,
        icon: wslIconForDistro(name),
      })),
    ]
  }
  return [
    { label: "Auto ($SHELL)", value: "auto", icon: isMac ? "macos.svg" : "linux.svg" },
    // bash/zsh/fish/sh 暂无对应素材，回退终端图标；往 assets/icons-default/
    // 丢同名 svg（如 bash.svg）后在此补映射即可
    { label: "Bash", value: "bash" },
    { label: "Zsh", value: "zsh" },
    { label: "Fish", value: "fish" },
    { label: "POSIX sh", value: "sh" },
  ]
}

export const useStartupStore = defineStore("startup", () => {
  const initial = loadConfig()
  const openLocalOnStart = ref<boolean>(initial.openLocalOnStart)
  const defaultShell = ref<string>(initial.defaultShell)
  const shellCommand = ref<string>(initial.shellCommand)
  const restoreTabs = ref<boolean>(initial.restoreTabs)
  const autoConnectRememberedTabs = ref<boolean>(
    initial.autoConnectRememberedTabs,
  )
  const aiAssistantEnabled = ref<boolean>(initial.aiAssistantEnabled)
  const localInitCommand = ref<string>(initial.localInitCommand)
  const cwdFollowEnabled = ref<boolean>(initial.cwdFollowEnabled)
  const sftpCwdFollowEnabled = ref<boolean>(initial.sftpCwdFollowEnabled)
  // 运行时扫描到的 WSL 发行版（不持久化，随系统安装/卸载动态变化）
  const wslDistros = ref<string[]>([])
  let wslDistrosInflight: Promise<void> | null = null

  function persist() {
    if (typeof localStorage === "undefined") return
    try {
      const snapshot: StartupConfig = {
        openLocalOnStart: openLocalOnStart.value,
        defaultShell: defaultShell.value,
        shellCommand: shellCommand.value,
        restoreTabs: restoreTabs.value,
        autoConnectRememberedTabs: autoConnectRememberedTabs.value,
        aiAssistantEnabled: aiAssistantEnabled.value,
        localInitCommand: localInitCommand.value,
        cwdFollowEnabled: cwdFollowEnabled.value,
        sftpCwdFollowEnabled: sftpCwdFollowEnabled.value,
      }
      localStorage.setItem(STORAGE_KEY, JSON.stringify(snapshot))
    } catch {
      // ignore quota / disabled
    }
  }

  watch(
    [
      openLocalOnStart,
      defaultShell,
      shellCommand,
      restoreTabs,
      autoConnectRememberedTabs,
      aiAssistantEnabled,
      localInitCommand,
      cwdFollowEnabled,
      sftpCwdFollowEnabled,
    ],
    persist,
  )

  function setOpenLocalOnStart(v: boolean) {
    openLocalOnStart.value = v
  }
  function setDefaultShell(v: string) {
    defaultShell.value = v.trim() || "auto"
  }
  function setShellCommand(v: string) {
    shellCommand.value = v.trim()
  }
  function setRestoreTabs(v: boolean) {
    restoreTabs.value = v
  }
  function setAutoConnectRememberedTabs(v: boolean) {
    autoConnectRememberedTabs.value = v
  }
  function setAiAssistantEnabled(v: boolean) {
    aiAssistantEnabled.value = v
  }
  function setLocalInitCommand(v: string) {
    localInitCommand.value = v.trim()
  }
  function setCwdFollowEnabled(v: boolean) {
    cwdFollowEnabled.value = v
  }
  function setSftpCwdFollowEnabled(v: boolean) {
    sftpCwdFollowEnabled.value = v
  }

  /** 拉取本机 WSL 发行版列表；非 Windows 直接跳过。并发调用合并为同一请求，
   *  扫描失败静默保留空列表，不影响静态 Shell 候选。 */
  function refreshWslDistros(): Promise<void> {
    const platform =
      typeof navigator !== "undefined" ? (navigator.platform || "") : ""
    if (!/Win/i.test(platform)) return Promise.resolve()
    if (wslDistrosInflight) return wslDistrosInflight
    wslDistrosInflight = listWslDistros()
      .then((r) => {
        wslDistros.value = Array.isArray(r?.distros)
          ? r.distros.filter((d) => typeof d === "string" && d.trim().length > 0)
          : []
      })
      .catch(() => {
        // ignore：保留现有候选
      })
      .finally(() => {
        wslDistrosInflight = null
      })
    return wslDistrosInflight
  }

  return {
    openLocalOnStart,
    defaultShell,
    shellCommand,
    restoreTabs,
    autoConnectRememberedTabs,
    aiAssistantEnabled,
    localInitCommand,
    cwdFollowEnabled,
    sftpCwdFollowEnabled,
    wslDistros,
    setOpenLocalOnStart,
    setDefaultShell,
    setShellCommand,
    setRestoreTabs,
    setAutoConnectRememberedTabs,
    setAiAssistantEnabled,
    setLocalInitCommand,
    setCwdFollowEnabled,
    setSftpCwdFollowEnabled,
    refreshWslDistros,
  }
})
