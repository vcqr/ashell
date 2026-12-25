import { describe, expect, test } from "bun:test"
import {
  CommandInputTracker,
  type CommandInputEnv,
  type LineCapture,
  type TrackerSignal,
} from "../commandInputTracker"
import { isPasswordPromptLine } from "../commandPrivacy"

interface SimRow {
  text: string
  isWrapped: boolean
}

/** 模拟 xterm 屏幕缓冲：区分“远端写出的输出”和“用户键盘输入但远端未回显”。 */
class SimScreen {
  readonly cols: number
  rows: SimRow[] = [{ text: "", isWrapped: false }]
  rowIndex = 0
  col = 0
  alternate = false
  sudoArmed = false
  private readonly markers: { line: number; disposed: boolean }[] = []

  constructor(cols = 80) {
    this.cols = cols
  }

  /** 远端 PTY/SSH 通道输出到终端的可见内容（xterm.write 的效果） */
  write(data: string): void {
    for (const ch of data) {
      if (ch === "\r") {
        this.col = 0
      } else if (ch === "\n") {
        this.newline(false)
      } else if (ch >= " ") {
        const row = this.rows[this.rowIndex]
        if (!row) continue
        const before = row.text.slice(0, this.col)
        const after = row.text.slice(this.col + 1)
        row.text = before + ch + after
        this.col++
        if (this.col >= this.cols) {
          this.newline(true)
        }
      }
    }
  }

  private newline(wrapped: boolean): void {
    this.rows.push({ text: "", isWrapped: wrapped })
    this.rowIndex = this.rows.length - 1
    this.col = 0
  }

  /** 模拟 shell/readline 对可打印按键的回显 */
  echoInput(text: string): void {
    this.write(text)
  }

  private bounds(row: number): { startY: number; endY: number } {
    let startY = row
    let endY = row
    while (startY > 0) {
      const cur = this.rows[startY]
      if (!cur || !cur.isWrapped) break
      startY--
    }
    while (endY < this.rows.length - 1) {
      const next = this.rows[endY + 1]
      if (!next || !next.isWrapped) break
      endY++
    }
    return { startY, endY }
  }

  lineBeforeCursor(): string {
    const { startY } = this.bounds(this.rowIndex)
    const parts: string[] = []
    for (let y = startY; y <= this.rowIndex; y++) {
      const row = this.rows[y]
      if (!row) break
      parts.push(y < this.rowIndex ? row.text : row.text.slice(0, this.col))
    }
    return parts.join("")
  }

  logicalLineAt(row: number): string {
    if (row < 0 || row >= this.rows.length) return null as unknown as string
    const { startY, endY } = this.bounds(row)
    return this.rows
      .slice(startY, endY + 1)
      .map((r) => r.text)
      .join("")
  }

  logicalLine(): string {
    return this.rows
      .slice(this.bounds(this.rowIndex).startY, this.bounds(this.rowIndex).endY + 1)
      .map((r) => r.text)
      .join("")
  }

  env(): CommandInputEnv {
    return {
      isAlternateScreen: () => this.alternate,
      isSudoPromptActive: () => this.sudoArmed,
      getLineBeforeCursor: () => this.lineBeforeCursor(),
      getLogicalLine: () => this.logicalLine(),
      captureLogicalLine: (): LineCapture | null => {
        const marker = { line: this.rowIndex, disposed: false }
        this.markers.push(marker)
        return {
          read: () => (marker.disposed ? null : this.logicalLineAt(marker.line)),
          dispose: () => {
            marker.disposed = true
          },
        }
      },
    }
  }
}

class FakeClock {
  private now = 0
  private seq = 0
  private jobs: { id: number; at: number; order: number; fn: () => void }[] = []

  setTimer = (fn: () => void, ms: number): unknown => {
    const id = ++this.seq
    this.jobs.push({ id, at: this.now + ms, order: id, fn })
    return id
  }

  clearTimer = (id: unknown): void => {
    this.jobs = this.jobs.filter((j) => j.id !== id)
  }

  advance(ms: number): void {
    const target = this.now + ms
    for (;;) {
      const due = this.jobs
        .filter((j) => j.at <= target)
        .sort((a, b) => a.at - b.at || a.order - b.order)[0]
      if (!due) break
      this.jobs = this.jobs.filter((j) => j.id !== due.id)
      this.now = due.at
      due.fn()
    }
    this.now = target
  }
}

interface Harness {
  screen: SimScreen
  clock: FakeClock
  tracker: CommandInputTracker
  learned: string[]
  typeText: (text: string, opts?: { echo?: boolean; outputHook?: boolean }) => void
  pressEnter: (afterShellOutput?: () => void) => void
}

function makeHarness(cols = 80, echoCheckDelaysMs?: readonly number[]): Harness {
  const screen = new SimScreen(cols)
  const clock = new FakeClock()
  const learned: string[] = []
  const tracker = new CommandInputTracker({
    env: screen.env(),
    onLearn: (cmd) => learned.push(cmd),
    echoCheckDelaysMs,
    setTimer: clock.setTimer,
    clearTimer: clock.clearTimer,
  })

  const typeText = (text: string, opts?: { echo?: boolean; outputHook?: boolean }) => {
    const echo = opts?.echo ?? true
    const outputHook = opts?.outputHook ?? true
    for (const ch of text) {
      tracker.handleInput(ch)
      if (echo) screen.echoInput(ch)
      if (outputHook) {
        if (tracker.handleOutput() === "dismiss") {
          // 与 composable 一致：dismiss 时弹窗关闭
        }
      }
    }
  }

  const pressEnter = (afterShellOutput?: () => void) => {
    tracker.handleInput("\r")
    afterShellOutput?.()
    tracker.handleOutput()
  }

  return { screen, clock, tracker, learned, typeText, pressEnter }
}

describe("CommandInputTracker 密码提示防记录", () => {
  test("sudo 手动输入密码（含输错重试）只记录 sudo 命令本身", () => {
    const h = makeHarness()
    h.screen.write("alice@host:~$ ")
    h.typeText("sudo apt update")
    h.pressEnter(() => {
      h.screen.write("\r\n[sudo] password for alice: ")
      h.screen.sudoArmed = true
    })

    // 第一个字符前 sudoArmed 尚未撤掉；输入一个字符后后端会撤掉 sudoArmed
    h.tracker.handleInput("S")
    h.screen.sudoArmed = false
    // 其余字符不来自回显，只测本地 inputBuffer 是否被污染
    for (const ch of "up3rSecret!") {
      const signal = h.tracker.handleInput(ch)
      expect(signal).toBe("dismiss")
      expect(h.tracker.getSuggestQuery()).toBe(null)
    }

    h.pressEnter(() => {
      h.screen.write("\r\nSorry, try again.\r\n[sudo] password for alice: ")
    })
    h.typeText("SecondTryPassword99", { echo: false })
    expect(h.tracker.getSuggestQuery()).toBe(null)
    h.pressEnter(() => {
      h.screen.write("\r\nDone.\r\nalice@host:~$ ")
    })

    h.clock.advance(1000)
    expect(h.learned).toEqual(["sudo apt update"])
  })

  test("ssh 登录密码、mysql -p、passwd 改密过程中的密码均不入历史", () => {
    const h = makeHarness()

    // 1) ssh 远端密码提示
    h.screen.write("$ ")
    h.typeText("ssh deploy@10.0.0.5")
    h.pressEnter(() => {
      h.screen.write("\r\ndeploy@10.0.0.5's password: ")
    })
    h.typeText("SshSecretPass!", { echo: false })
    h.pressEnter(() => {
      h.screen.write("\r\nWelcome\r\nremote$ ")
    })

    // 2) mysql Enter password:
    h.screen.write("remote$ ")
    h.typeText("mysql -u root -p")
    h.pressEnter(() => {
      h.screen.write("\r\nEnter password: ")
    })
    h.typeText("MySqlRootPass", { echo: false })
    h.pressEnter(() => {
      h.screen.write("\r\nmysql> ")
    })
    // 退出 mysql 回到 shell
    h.screen.write("\r\nremote$ ")

    // 3) passwd 两轮新密码
    h.typeText("passwd")
    h.pressEnter(() => {
      h.screen.write("\r\nCurrent password: ")
    })
    h.typeText("OldPass123", { echo: false })
    h.pressEnter(() => {
      h.screen.write("\r\nNew password: ")
    })
    h.typeText("NewPass456", { echo: false })
    h.pressEnter(() => {
      h.screen.write("\r\nRetype new password: ")
    })
    h.typeText("NewPass456", { echo: false })
    h.pressEnter(() => {
      h.screen.write("\r\npasswd: password updated successfully\r\nremote$ ")
    })

    h.clock.advance(1000)
    expect(h.learned).toEqual(["ssh deploy@10.0.0.5", "mysql -u root -p", "passwd"])
    expect(h.learned.join(" ")).not.toContain("Secret")
    expect(h.learned.join(" ")).not.toContain("Pass")
  })

  test("提示文本不含 password 的自定义隐藏提示也靠未回显特征拦截", () => {
    // 提示符 ">> " 与任何密码词都不沾边
    expect(isPasswordPromptLine(">> ")).toBe(false)

    const h = makeHarness()
    h.screen.write("alice@host:~$ ")
    h.typeText("sudo -p '>> ' ls")
    h.pressEnter(() => {
      h.screen.write("\r\n>> ")
    })
    h.typeText("CustomHiddenSecret777", { echo: false })
    // 即使未知提示没有命中密码正则、弹出了建议，Enter 仍须因未回显拒绝学习
    h.pressEnter(() => {
      h.screen.write("\r\nalice@host:~$ ")
    })
    h.clock.advance(1000)

    // read -s 无提示静默读取
    h.screen.write(">> ")
    h.typeText("read -s token", { echo: true })
    h.pressEnter(() => {
      h.screen.write("\r\n")
    })
    h.typeText("SilentTokenValue42", { echo: false })
    h.pressEnter(() => {
      h.screen.write("\r\nalice@host:~$ ")
    })
    h.clock.advance(1000)

    expect(h.learned).toEqual(["sudo -p '>> ' ls", "read -s token"])
  })

  test("高延迟链路：普通命令回显晚于回车到达仍可补学，隐藏密码永不入库", () => {
    const h = makeHarness()
    h.screen.write("$ ")
    // 用户敲完命令立即按 Enter，远端回显还在网络途中（屏幕尚未出现字符）
    for (const ch of "kubectl get pods -n prod") {
      h.tracker.handleInput(ch)
    }
    expect(h.screen.lineBeforeCursor()).toBe("$ ")
    h.tracker.handleInput("\r")
    expect(h.learned).toEqual([])

    // 120ms 内回显才到达：行被推入上方，marker 仍能指回原命令行
    h.screen.write("kubectl get pods -n prod\r\nNAME READY\r\n$ ")
    h.clock.advance(150)
    expect(h.learned).toEqual(["kubectl get pods -n prod"])

    // 高延迟下的隐藏密码：只有换行，没有密码字符回显
    h.screen.write("[sudo] password for alice: ")
    h.tracker.handleOutput()
    for (const ch of "LatePasswordSecret") h.tracker.handleInput(ch)
    h.tracker.handleInput("\r")
    h.screen.write("\r\n$ ")
    h.clock.advance(1000)
    expect(h.learned).toEqual(["kubectl get pods -n prod"])
  })
})

describe("CommandInputTracker 粘贴与特殊按键路径", () => {
  test("未开启 bracketed paste 时在密码提示处粘贴密码（带换行）绝不落库", () => {
    const h = makeHarness()
    h.screen.write("[sudo] password for alice: ")
    // 旧代码会在含 \r 的 onData 分支里直接 addToHistory("SuperSecretPwd")
    h.tracker.handleInput("SuperSecretPwd\r")
    expect(h.learned).toEqual([])
    h.tracker.handleOutput()

    // 紧接着再按一次回车也不能把缓冲里的残留学进去
    h.screen.write("\r\n[sudo] password for alice: ")
    h.tracker.handleInput("\r")
    h.clock.advance(1000)
    expect(h.learned).toEqual([])
  })

  test("多行脚本粘贴不逐行同步学习，避免把交互应答/密码行混入历史", () => {
    const h = makeHarness()
    h.screen.write("$ ")
    h.tracker.handleInput("echo one\rread -s secret\r")
    expect(h.learned).toEqual([])
    h.screen.write("echo one\r\none\r\nread -s secret\r\n$ ")
    h.tracker.handleInput("\r")
    h.screen.write("\r\n$ ")
    h.clock.advance(1000)
    // 回退只提取明确 shell 提示符后的内容，且未回显的 read 输入不会被读入
    expect(h.learned.every((c) => !c.includes("secret") || c.startsWith("read -s "))).toBe(true)
  })

  test("单行 bracketed paste 正常参与补全并在回显后学习，多行 bracketed paste 不落库", () => {
    const h = makeHarness()
    h.screen.write("$ ")
    expect(h.tracker.handleInput("\x1b[200~git sta\x1b[201~")).toBe("update")
    expect(h.tracker.getSuggestQuery()).toBe("git sta")
    h.screen.echoInput("git status")
    // 模拟补全接受后回车
    h.tracker.setInput("git status")
    h.pressEnter(() => {
      h.screen.write("\r\n$ ")
    })
    expect(h.learned).toEqual(["git status"])

    h.tracker.handleInput("\x1b[200~line1\rSuperSecretLine2\x1b[201~")
    h.clock.advance(1000)
    expect(h.learned).toEqual(["git status"])
  })

  test("方向键召回从真实提示符行提取命令，但拒绝召回含密命令", () => {
    const h = makeHarness()
    h.screen.write("user@host:~$ ")
    h.tracker.handleInput("\x1b[A")
    h.screen.write("docker compose up -d")
    h.tracker.handleInput("\r")
    h.screen.write("\r\n$ ")
    expect(h.learned).toEqual(["docker compose up -d"])

    h.tracker.handleInput("\x1b[A")
    // 模拟召回到上一条普通命令；再构造屏幕行为含密命令的情况
    h.tracker.handleInput("\x1b[A")
    const h2 = makeHarness()
    h2.screen.write("$ sshpass -p plainpw ssh host")
    h2.tracker.handleInput("\x1b[A")
    h2.tracker.handleInput("\r")
    expect(h2.learned).toEqual([])
  })

  test("前导空格、Ctrl+C/U、Ctrl+R、Tab 与 TUI 备用屏幕均不泄漏或错记", () => {
    const h = makeHarness()
    h.screen.write("$ ")
    h.typeText(" my secret cmd")
    expect(h.tracker.getSuggestQuery()).toBe(null)
    h.pressEnter(() => {
      h.screen.write("\r\n$ ")
    })
    expect(h.learned).toEqual([])

    h.typeText("partial secret")
    h.tracker.handleInput("\x03")
    expect(h.tracker.getInput()).toBe("")
    h.screen.write("^C\r\n$ ")

    // Ctrl+R 反搜后 inputBuffer 不可靠，只读屏幕明确提示行
    h.tracker.handleInput("\x12")
    expect(h.tracker.getInput()).toBe("")

    // Tab 补全标记不可靠，不误把旧 buffer 拼进命令
    h.typeText("gi")
    h.screen.write("t status")
    h.tracker.handleInput("\t")
    expect(h.tracker.getInput()).toBe("")

    // 备用屏幕输入不学习
    h.screen.alternate = true
    h.tracker.handleInput("q")
    h.tracker.handleInput("\r")
    expect(h.learned).toEqual([])
  })

  test("软换行的长命令能合并完整逻辑行再学习", () => {
    const h = makeHarness(20)
    const cmd = "kubectl get deployments -n production"
    h.screen.write("$ ")
    h.typeText(cmd)
    h.pressEnter(() => {
      h.screen.write("\r\n$ ")
    })
    expect(h.learned).toEqual([cmd])
  })

  test("输入含内嵌密码的命令本身不弹建议也不学习", () => {
    const h = makeHarness()
    h.screen.write("$ ")
    h.typeText("sshpass -p TopSecret123")
    expect(h.tracker.getSuggestQuery()).toBe(null)
    h.typeText(" ssh user@host")
    h.pressEnter(() => {
      h.screen.write("\r\n$ ")
    })
    expect(h.learned).toEqual([])

    // 普通 ssh 端口参数 -p 2222 不受影响
    h.typeText("ssh -p 2222 user@host")
    h.pressEnter(() => {
      h.screen.write("\r\n$ ")
    })
    expect(h.learned).toEqual(["ssh -p 2222 user@host"])
  })

  test("dispose 取消所有延迟回显复查且释放 marker", () => {
    const h = makeHarness()
    h.screen.write("$ ")
    for (const ch of "git status") h.tracker.handleInput(ch)
    h.tracker.handleInput("\r")
    h.tracker.dispose()
    h.screen.write("git status\r\n$ ")
    h.clock.advance(1000)
    expect(h.learned).toEqual([])
  })
})

describe("信号语义", () => {
  test("普通输入返回 update，Enter/ESC 返回 dismiss", () => {
    const h = makeHarness()
    const s: TrackerSignal = h.tracker.handleInput("l")
    expect(s).toBe("update")
    expect(h.tracker.handleInput("\x1b[A")).toBe("dismiss")
  })
})
