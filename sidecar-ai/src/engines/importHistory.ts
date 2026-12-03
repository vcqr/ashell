import { readFileSync } from "fs";

/**
 * 导入历史入上下文的共享协议。
 *
 * 宿主在用户勾选"纳入 AI 上下文"后，先把会话导出 JSON 写入
 * ~/.ashell/ai/imports/，再向 sidecar 发一行：
 *   [AI_IMPORT_HISTORY]{"type":"import_history","payload":{"path":"..","name":"..","count":N}}
 *
 * 数据行复用既有 "user" 帧通道（daemon 主循环按前缀路由，不进 handle()），
 * 文件传输避免把大历史塞进单行 stdin；引擎侧各自决定注入方式：
 * - pi      ：sendCustomMessage(triggerTurn:false) 静默入上下文，不触发模型回复
 * - claude  ：SDK 无注入 API，暂存路径，下一条真实提问前让模型用 Read 工具读文件
 */

export const IMPORT_HISTORY_TAG = "[AI_IMPORT_HISTORY]";

export interface ImportHistoryPayload {
  path: string;
  /** 展示用文件名 */
  name: string;
  /** 消息条数（前端已校验，此处仅透传给 UI 提示） */
  count: number;
}

export interface ImportedHistory {
  path: string;
  name: string;
  count: number;
  /** 序列化后的历史转写文本（用户：… / AI：…） */
  transcript: string;
}

/** 解析导入帧 payload 并读取历史文件，转为转写文本；失败抛错由调用方上报 */
export function loadImportedHistory(payload: string): ImportedHistory {
  const frame = JSON.parse(payload) as { type?: string; payload?: Partial<ImportHistoryPayload> };
  const p = frame.payload;
  if (!p || typeof p.path !== "string" || !p.path) {
    throw new Error("import history payload missing path");
  }
  const raw = readFileSync(p.path, "utf-8");
  const parsed = JSON.parse(raw) as {
    messages?: Array<{ role?: string; content?: string; isProcess?: boolean; thinking?: boolean }>;
  };
  const msgs = Array.isArray(parsed.messages) ? parsed.messages : [];
  const parts: string[] = [
    "[以下是导入的历史对话记录，供你参考，请结合它们回答后续问题。]",
    "",
  ];
  let count = 0;
  for (const m of msgs) {
    if (m.isProcess || m.thinking) continue;
    const body = (m.content ?? "").trim();
    if (!body) continue;
    parts.push(m.role === "user" ? `用户：${body}` : `AI：${body}`, "");
    count += 1;
  }
  parts.push("[历史记录结束]");
  return {
    path: p.path,
    name: typeof p.name === "string" && p.name ? p.name : p.path.split("/").pop() ?? "history.json",
    count: typeof p.count === "number" ? p.count : count,
    transcript: parts.join("\n"),
  };
}
