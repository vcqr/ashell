import { getCurrentWindow } from "@tauri-apps/api/window";
import { busEmit, busListen, type UnlistenFn } from "@/utils/eventBus"
import { getWindowId, isTauri } from "@/utils/platform"

/**
 * 跨窗口设置同步。
 *
 * 设置独立窗口化后，每个窗口仍是独立的 Vue + Pinia 实例（localStorage 同源
 * 共享但无事件通知），本模块提供一条轻量广播：设置窗口改动落盘后通知其他
 * 窗口重读 localStorage 并重放（主题/强调色/界面字体/窗口外观/快捷键/语言）。
 *
 * 防自环约定：广播 payload 携带 origin（Tauri window label / Web 标签页 id），
 * 接收方忽略自己的事件。重放侧必须直接给 ref 赋值或走不走通知的入口，
 * 不能调用带 notifySettingsChanged 的 setter，否则会形成 A→B→A 广播风暴
 * （见 terminal store / useUiFont / useTheme 各 sync 实现的注释）。
 */

const CHANGED_EVENT = "ashell:settings-changed"
const GOTO_EVENT = "ashell:settings-goto"

interface SettingsChangedPayload {
  origin: string
}

/** 当前窗口 id：桌面用 window label，Web 用每标签页随机 id（与 broadcast 一致） */
function selfWindowId(): string {
  // getCurrentWindow 只允许在 isTauri 分支内调用（浏览器端会抛错），
  // 与 useWindowControls 同款守卫；静态 import 本身无害
  return isTauri ? getCurrentWindow().label : getWindowId();
}

/**
 * 广播"设置已变更"。由设置变更的用户动作入口调用（带未变化守卫，
 * 避免窗口启动自应用时产生无谓广播）。
 */
export function notifySettingsChanged(): void {
  busEmit<SettingsChangedPayload>(CHANGED_EVENT, { origin: selfWindowId() })
}

/**
 * 安装重放监听：收到其他窗口的设置变更通知后执行 onChanged（重读
 * localStorage 并重放）。返回取消监听函数。
 */
export async function installSettingsSync(
  onChanged: () => void,
): Promise<UnlistenFn> {
  const self = selfWindowId()
  return busListen<SettingsChangedPayload>(CHANGED_EVENT, (payload) => {
    if (payload?.origin === self) return;
    onChanged();
  })
}

/** 请求设置窗口跳到指定分区（深链「添加供应商」/ 窗口内 ⌘⇧M 共用） */
export function emitSettingsGoto(tab: string): void {
  busEmit<{ tab: string }>(GOTO_EVENT, { tab })
}

/** 订阅跳分区请求；仅设置窗口安装，无 origin 过滤（幂等跳转） */
export async function listenSettingsGoto(
  handler: (tab: string) => void,
): Promise<UnlistenFn> {
  return busListen<{ tab: string }>(GOTO_EVENT, (payload) => {
    if (payload?.tab) handler(payload.tab)
  })
}
