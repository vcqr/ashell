import { describe, expect, test } from "bun:test"

class MemoryStorage {
  private readonly data = new Map<string, string>()

  get length(): number {
    return this.data.size
  }

  getItem(key: string): string | null {
    return this.data.get(key) ?? null
  }

  setItem(key: string, value: string): void {
    this.data.set(key, String(value))
  }

  removeItem(key: string): void {
    this.data.delete(key)
  }

  clear(): void {
    this.data.clear()
  }

  key(index: number): string | null {
    return [...this.data.keys()][index] ?? null
  }
}

const storage = new MemoryStorage()
Object.defineProperty(globalThis, "localStorage", {
  value: storage,
  configurable: true,
})

// 在模块首次加载前预置旧版本遗留的含密历史与已废弃黑名单键
storage.setItem(
  "ashell-command-history",
  JSON.stringify([
    "git status",
    "sshpass -p legacy-password ssh root@10.0.0.2",
    "PGPASSWORD=pg-secret psql",
    "docker login -p docker-secret",
    "kubectl get pods",
  ]),
)
storage.setItem("ashell-command-blocklist", JSON.stringify(["legacy"]))

const {
  clearCommandSuggestData,
  getRecentCommands,
  getSafeCommandHistory,
  replaceCommandHistory,
} = await import("../../composables/useCommandSuggest")

describe("useCommandSuggest 历史存储与备份边界", () => {
  // 注意：模块状态在文件内共享，按声明顺序执行；首个用例依赖首次 ensureLoaded 的加载清洗。
  test("首次加载时清洗 localStorage 旧敏感项并立即回写磁盘", () => {
    const safe = getSafeCommandHistory()
    expect(safe).toEqual(["git status", "kubectl get pods"])
    expect(getRecentCommands(10)).toEqual(["kubectl get pods", "git status"])
    expect(storage.getItem("ashell-command-blocklist")).toBe(null)

    const persisted = JSON.parse(storage.getItem("ashell-command-history") ?? "[]") as unknown
    expect(persisted).toEqual(["git status", "kubectl get pods"])
  })

  test("备份恢复统一过滤含密历史、立即落盘且重建学习首词", () => {
    clearCommandSuggestData()
    const restored = replaceCommandHistory([
      "git status",
      "mysql -uroot -pInlineSecret",
      "curl -u admin:pw https://example.com",
      "npm run build",
      "npm run build",
    ])
    expect(restored).toEqual(["git status", "npm run build"])
    expect(JSON.parse(storage.getItem("ashell-command-history") ?? "[]")).toEqual([
      "git status",
      "npm run build",
    ])
    expect(getSafeCommandHistory()).toEqual(["git status", "npm run build"])
  })

  test("清空历史取消待写定时器并移除持久化数据", () => {
    replaceCommandHistory(["echo hello"])
    clearCommandSuggestData()
    expect(getSafeCommandHistory()).toEqual([])
    expect(getRecentCommands()).toEqual([])
    expect(storage.getItem("ashell-command-history")).toBe(null)
  })
})
