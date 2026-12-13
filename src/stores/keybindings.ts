import { defineStore } from "pinia";
import { reactive, ref, watch } from "vue";
import { detectMac } from "@/utils/platform";
import { notifySettingsChanged } from "@/utils/settingsSync";

export interface KeyBinding {
  key: string;
  ctrl: boolean;
  meta: boolean;
  shift: boolean;
  alt: boolean;
}

export type ShortcutActionId =
  | "tab.new"
  | "tab.close"
  | "tab.next"
  | "tab.prev"
  | "tab.jump"
  | "view.splitRight"
  | "view.splitDown"
  | "view.splitGrid"
  | "view.splitClose"
  | "view.focusNextPane"
  | "term.copy"
  | "term.paste"
  | "font.zoomIn"
  | "font.zoomOut"
  | "font.zoomReset"
  | "search.toggle"
  | "panel.hosts"
  | "panel.quickConnect"
  | "panel.settings"
  | "panel.ai"
  | "panel.sftp"
  | "panel.aiProviders"
  | "panel.hostInfo"
  | "panel.forward"
  | "panel.template"
  | "panel.activityBar";

export type ShortcutCategory = "tabs" | "terminal" | "search" | "panels";

export interface ShortcutActionDef {
  id: ShortcutActionId;
  category: ShortcutCategory;
  defaults: { mac: KeyBinding; win: KeyBinding };
}

export const isMac = detectMac();

const STORAGE_KEY = "ashell:keybindings";

export const SHORTCUT_ACTIONS: ShortcutActionDef[] = [
  {
    id: "tab.new",
    category: "tabs",
    defaults: {
      mac: { key: "t", ctrl: false, meta: true, shift: false, alt: false },
      win: { key: "t", ctrl: true, meta: false, shift: false, alt: false },
    },
  },
  {
    id: "tab.close",
    category: "tabs",
    defaults: {
      mac: { key: "w", ctrl: false, meta: true, shift: true, alt: false },
      win: { key: "w", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "tab.next",
    category: "tabs",
    defaults: {
      mac: { key: "tab", ctrl: true, meta: false, shift: false, alt: false },
      win: { key: "tab", ctrl: true, meta: false, shift: false, alt: false },
    },
  },
  {
    id: "tab.prev",
    category: "tabs",
    defaults: {
      mac: { key: "tab", ctrl: true, meta: false, shift: true, alt: false },
      win: { key: "tab", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "tab.jump",
    category: "tabs",
    defaults: {
      mac: { key: "digit", ctrl: false, meta: true, shift: false, alt: false },
      win: { key: "digit", ctrl: true, meta: false, shift: false, alt: true },
    },
  },
  {
    id: "view.splitRight",
    category: "tabs",
    defaults: {
      mac: { key: "\\", ctrl: false, meta: true, shift: false, alt: false },
      win: { key: "\\", ctrl: true, meta: false, shift: false, alt: false },
    },
  },
  {
    id: "view.splitDown",
    category: "tabs",
    defaults: {
      mac: { key: "\\", ctrl: false, meta: true, shift: true, alt: false },
      win: { key: "\\", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "view.splitClose",
    category: "tabs",
    defaults: {
      mac: { key: "\\", ctrl: false, meta: true, shift: false, alt: true },
      win: { key: "\\", ctrl: true, meta: false, shift: false, alt: true },
    },
  },
  {
    id: "view.splitGrid",
    category: "tabs",
    defaults: {
      mac: { key: "g", ctrl: false, meta: true, shift: false, alt: true },
      win: { key: "g", ctrl: true, meta: false, shift: false, alt: true },
    },
  },
  {
    id: "view.focusNextPane",
    category: "tabs",
    defaults: {
      mac: { key: "arrowright", ctrl: false, meta: true, shift: false, alt: true },
      win: { key: "arrowright", ctrl: true, meta: false, shift: false, alt: true },
    },
  },
  {
    id: "term.copy",
    category: "terminal",
    defaults: {
      mac: { key: "c", ctrl: true, meta: false, shift: true, alt: false },
      win: { key: "c", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "term.paste",
    category: "terminal",
    defaults: {
      mac: { key: "v", ctrl: true, meta: false, shift: true, alt: false },
      win: { key: "v", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "font.zoomIn",
    category: "terminal",
    defaults: {
      mac: { key: "=", ctrl: false, meta: true, shift: false, alt: false },
      win: { key: "=", ctrl: true, meta: false, shift: false, alt: false },
    },
  },
  {
    id: "font.zoomOut",
    category: "terminal",
    defaults: {
      mac: { key: "-", ctrl: false, meta: true, shift: false, alt: false },
      win: { key: "-", ctrl: true, meta: false, shift: false, alt: false },
    },
  },
  {
    id: "font.zoomReset",
    category: "terminal",
    defaults: {
      mac: { key: "0", ctrl: false, meta: true, shift: false, alt: false },
      win: { key: "0", ctrl: true, meta: false, shift: false, alt: false },
    },
  },
  {
    id: "search.toggle",
    category: "search",
    defaults: {
      mac: { key: "f", ctrl: false, meta: true, shift: false, alt: false },
      win: { key: "f", ctrl: true, meta: false, shift: false, alt: false },
    },
  },
  {
    id: "panel.hosts",
    category: "panels",
    defaults: {
      mac: { key: "h", ctrl: false, meta: true, shift: true, alt: false },
      win: { key: "h", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "panel.quickConnect",
    category: "panels",
    defaults: {
      mac: { key: "k", ctrl: false, meta: true, shift: true, alt: false },
      win: { key: "k", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "panel.settings",
    category: "panels",
    defaults: {
      mac: { key: ",", ctrl: false, meta: true, shift: false, alt: false },
      win: { key: ",", ctrl: true, meta: false, shift: false, alt: false },
    },
  },
  {
    id: "panel.ai",
    category: "panels",
    defaults: {
      mac: { key: "a", ctrl: false, meta: true, shift: true, alt: false },
      win: { key: "a", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "panel.sftp",
    category: "panels",
    defaults: {
      mac: { key: "s", ctrl: false, meta: true, shift: true, alt: false },
      win: { key: "s", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "panel.aiProviders",
    category: "panels",
    defaults: {
      mac: { key: "m", ctrl: false, meta: true, shift: true, alt: false },
      win: { key: "m", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "panel.hostInfo",
    category: "panels",
    defaults: {
      mac: { key: "i", ctrl: false, meta: true, shift: true, alt: false },
      win: { key: "i", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "panel.forward",
    category: "panels",
    defaults: {
      mac: { key: "p", ctrl: false, meta: true, shift: true, alt: false },
      win: { key: "p", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "panel.template",
    category: "panels",
    defaults: {
      mac: { key: "l", ctrl: false, meta: true, shift: true, alt: false },
      win: { key: "l", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
  {
    id: "panel.activityBar",
    category: "panels",
    defaults: {
      mac: { key: "b", ctrl: false, meta: true, shift: false, alt: false },
      // 不用裸 Ctrl+B：tmux 默认前缀就是 C-b，终端里按 Ctrl+B 会被这里
      // 拦截消费（侧边栏开关），tmux 切窗口/建窗口全部失效。也不用
      // Ctrl+Alt+B：Ctrl+Alt 在 Windows 是 AltGr 合成键，部分布局/输入法
      // 下会触发系统行为。取 Ctrl+Shift+B 与面板家族（Ctrl+Shift+I/P）一致，
      // web 版 Chrome 书签栏开关同键，由 GUARD 特判防下（见 App.vue）。
      win: { key: "b", ctrl: true, meta: false, shift: true, alt: false },
    },
  },
];

const ACTION_MAP = Object.fromEntries(
  SHORTCUT_ACTIONS.map((a) => [a.id, a]),
) as Record<ShortcutActionId, ShortcutActionDef>;

type KeybindingsMap = Record<ShortcutActionId, KeyBinding | null>;

function defaultBindings(): KeybindingsMap {
  const result = {} as KeybindingsMap;
  for (const def of SHORTCUT_ACTIONS) {
    result[def.id] = isMac ? { ...def.defaults.mac } : { ...def.defaults.win };
  }
  return result;
}

function isValidBinding(v: unknown): v is KeyBinding {
  if (typeof v !== "object" || v === null) return false;
  const b = v as Record<string, unknown>;
  return (
    typeof b.key === "string" &&
    b.key.length > 0 &&
    typeof b.ctrl === "boolean" &&
    typeof b.meta === "boolean" &&
    typeof b.shift === "boolean" &&
    typeof b.alt === "boolean"
  );
}

function loadConfig(): KeybindingsMap {
  const defaults = defaultBindings();
  if (typeof localStorage === "undefined") return defaults;
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return defaults;
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    const result = { ...defaults };
    for (const def of SHORTCUT_ACTIONS) {
      const v = parsed[def.id];
      if (v === null) {
        result[def.id] = null;
      } else if (isValidBinding(v)) {
        result[def.id] = v;
      }
    }
    // 存量迁移：panel.activityBar 历史默认伤过两类键位——裸 Ctrl+B 撞 tmux
    // 前缀（终端里被侧边栏开关消费，tmux 切窗口全部失效），Ctrl+Alt+B 撞
    // Windows 的 AltGr 合成键。恰为这两个历史值的迁移到当前默认；用户显式
    // 改成其他组合（含又改回历史值）的尊重不动
    const LEGACY_ACTIVITY_BAR = [
      { key: "b", ctrl: true, meta: false, shift: false, alt: false }, // 裸 Ctrl+B
      { key: "b", ctrl: true, meta: false, shift: false, alt: true }, // Ctrl+Alt+B
    ];
    if (LEGACY_ACTIVITY_BAR.some((l) => sameBinding(result["panel.activityBar"], l))) {
      result["panel.activityBar"] = defaults["panel.activityBar"];
    }
    return result;
  } catch {
    return defaults;
  }
}

/** Match a KeyboardEvent against a binding. Returns false if binding is null/empty. */
export function matchesBinding(
  binding: KeyBinding | null,
  e: KeyboardEvent,
): boolean {
  if (!binding || !binding.key) return false;
  if (e.ctrlKey !== binding.ctrl) return false;
  if (e.metaKey !== binding.meta) return false;
  if (e.shiftKey !== binding.shift) return false;
  if (e.altKey !== binding.alt) return false;
  const key = e.key.toLowerCase();
  const bk = binding.key.toLowerCase();
  if (bk === "digit") return /^[1-9]$/.test(key);
  return key === bk;
}

/**
 * 判断两个绑定是否为同一组合键（key 与四个修饰键一致）。
 * key 比对是 digit 感知的：存储态 "digit"（tab.jump 的归一化形态）与
 * 录制态的任意数字 1-9 视为同一组合键，双向成立。
 */
export function sameBinding(a: KeyBinding | null, b: KeyBinding | null): boolean {
  if (!a || !b) return false;
  if (
    a.ctrl !== b.ctrl ||
    a.meta !== b.meta ||
    a.shift !== b.shift ||
    a.alt !== b.alt
  ) {
    return false;
  }
  const ak = a.key.toLowerCase();
  const bk = b.key.toLowerCase();
  if (bk === "digit") return /^[1-9]$/.test(ak);
  if (ak === "digit") return /^[1-9]$/.test(bk);
  return ak === bk;
}

/** Format a binding into display segments (e.g., ["⌘", "T"] or ["Ctrl", "Shift", "W"]). */
export function formatBinding(binding: KeyBinding | null): string[] {
  if (!binding || !binding.key) return [];
  const parts: string[] = [];
  if (isMac) {
    if (binding.ctrl) parts.push("⌃");
    if (binding.alt) parts.push("⌥");
    if (binding.shift) parts.push("⇧");
    if (binding.meta) parts.push("⌘");
  } else {
    if (binding.ctrl) parts.push("Ctrl");
    if (binding.alt) parts.push("Alt");
    if (binding.shift) parts.push("Shift");
    if (binding.meta) parts.push("Win");
  }
  let keyDisplay: string;
  switch (binding.key.toLowerCase()) {
    case "digit":
      keyDisplay = "1-9";
      break;
    case "tab":
      keyDisplay = "Tab";
      break;
    case " ":
      keyDisplay = "Space";
      break;
    case "enter":
      keyDisplay = "Enter";
      break;
    case "escape":
      keyDisplay = "Esc";
      break;
    case "backspace":
      keyDisplay = "⌫";
      break;
    case "delete":
      keyDisplay = "Del";
      break;
    case "arrowup":
      keyDisplay = "↑";
      break;
    case "arrowdown":
      keyDisplay = "↓";
      break;
    case "arrowleft":
      keyDisplay = "←";
      break;
    case "arrowright":
      keyDisplay = "→";
      break;
    default:
      keyDisplay =
        binding.key.length === 1 ? binding.key.toUpperCase() : binding.key;
  }
  parts.push(keyDisplay);
  return parts;
}

export const useKeybindingStore = defineStore("keybindings", () => {
  const initial = loadConfig();
  const bindings = reactive<KeybindingsMap>({ ...initial });

  /** 录制中标志——为 true 时所有快捷键处理器跳过拦截，让录制器独占按键 */
  const recording = ref(false);

  function persist() {
    if (typeof localStorage === "undefined") return;
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(bindings));
    } catch {
      // ignore
    }
  }

  watch(bindings, persist, { deep: true });

  function getBinding(id: ShortcutActionId): KeyBinding | null {
    return bindings[id];
  }

  function setBinding(id: ShortcutActionId, binding: KeyBinding | null) {
    if (binding && id === "tab.jump") {
      binding = { ...binding, key: "digit" };
    }
    bindings[id] = binding;
    // 用户动作入口：通知其他窗口重放（reload 直接改 bindings，不再触发）
    notifySettingsChanged();
  }

  function resetBinding(id: ShortcutActionId) {
    const def = ACTION_MAP[id];
    bindings[id] = isMac
      ? { ...def.defaults.mac }
      : { ...def.defaults.win };
    notifySettingsChanged();
  }

  function resetAll() {
    const defaults = defaultBindings();
    for (const def of SHORTCUT_ACTIONS) {
      bindings[def.id] = defaults[def.id];
    }
    notifySettingsChanged();
  }

  /**
   * 跨窗口设置重放：重读持久化键位。直接改 bindings——deep watch 只会
   * persist 同值，不走 setBinding/reset* 通知入口，无广播风暴。
   */
  function reload() {
    const stored = loadConfig();
    for (const key of Object.keys(bindings) as (keyof KeybindingsMap)[]) {
      bindings[key] = stored[key];
    }
  }

  function getDefaultBinding(id: ShortcutActionId): KeyBinding {
    const def = ACTION_MAP[id];
    return isMac
      ? { ...def.defaults.mac }
      : { ...def.defaults.win };
  }

  return {
    bindings,
    recording,
    getBinding,
    setBinding,
    resetBinding,
    resetAll,
    getDefaultBinding,
    reload,
  };
});
