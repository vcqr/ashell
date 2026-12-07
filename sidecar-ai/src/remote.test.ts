import { afterEach, describe, expect, mock, spyOn, test } from "bun:test";
import { execRemoteCommand, type SshTarget } from "./remote";

const target: SshTarget = {
  addr: "127.0.0.1:8080",
  ssid: "session-1",
  token: "secret",
};

const originalFetch = globalThis.fetch;

afterEach(() => {
  globalThis.fetch = originalFetch;
});

function silenceLog() {
  return spyOn(console, "log").mockImplementation(() => {});
}

describe("execRemoteCommand", () => {
  test("映射结构化结果并发送认证、等待时间和尾换行", async () => {
    const log = silenceLog();
    let seenUrl = "";
    let seenInit: RequestInit | undefined;
    globalThis.fetch = mock(async (url: string | URL | Request, init?: RequestInit) => {
      seenUrl = String(url);
      seenInit = init;
      return new Response(
        JSON.stringify({
          code: 0,
          message: "ok",
          data: {
            output: "done\n",
            exit_code: 0,
            completed: true,
            timed_out: false,
            session_closed: false,
            truncated: true,
          },
        }),
        { status: 200 },
      );
    }) as unknown as typeof fetch;

    try {
      const result = await execRemoteCommand(target, "printf done", 2500);
      expect(seenUrl).toBe("http://127.0.0.1:8080/api/ssh/send/session-1?wait_ms=2500");
      expect(seenInit?.method).toBe("POST");
      expect(seenInit?.body).toBe("printf done\n");
      expect(seenInit?.headers).toEqual({
        "Content-Type": "text/plain",
        Authorization: "Bearer secret",
      });
      expect(result).toEqual({
        status: 200,
        output: "done\n",
        exitCode: 0,
        completed: true,
        timedOut: false,
        quiesced: false,
        sessionClosed: false,
        truncated: true,
      });
    } finally {
      log.mockRestore();
    }
  });

  test("兼容旧版字符串 data", async () => {
    const log = silenceLog();
    globalThis.fetch = mock(async () =>
      new Response(JSON.stringify({ code: 0, message: "ok", data: "legacy output" }), {
        status: 200,
      }),
    ) as unknown as typeof fetch;

    try {
      const result = await execRemoteCommand(target, "ls");
      expect(result.output).toBe("legacy output");
      expect(result.completed).toBe(false);
      expect(result.exitCode).toBeNull();
      expect(result.status).toBe(200);
    } finally {
      log.mockRestore();
    }
  });

  test("结构化缺省字段使用安全默认值", async () => {
    const log = silenceLog();
    globalThis.fetch = mock(async () =>
      new Response(JSON.stringify({ data: { timed_out: true, session_closed: true } }), {
        status: 200,
      }),
    ) as unknown as typeof fetch;

    try {
      const result = await execRemoteCommand(target, "ls");
      expect(result).toEqual({
        status: 200,
        output: "",
        exitCode: null,
        completed: false,
        timedOut: true,
        quiesced: false,
        sessionClosed: true,
        truncated: false,
      });
    } finally {
      log.mockRestore();
    }
  });

  test("静默软兜底标记透传为 quiesced", async () => {
    const log = silenceLog();
    globalThis.fetch = mock(async () =>
      new Response(
        JSON.stringify({
          data: { output: "partial", completed: false, quiesced: true, timed_out: false },
        }),
        { status: 200 },
      ),
    ) as unknown as typeof fetch;

    try {
      const result = await execRemoteCommand(target, "sudo -v");
      expect(result.quiesced).toBe(true);
      expect(result.timedOut).toBe(false);
      expect(result.exitCode).toBeNull();
      expect(result.output).toBe("partial");
    } finally {
      log.mockRestore();
    }
  });

  test("非 200 与非 JSON 响应保留原始文本", async () => {
    const log = silenceLog();
    globalThis.fetch = mock(async () => new Response("backend unavailable", { status: 503 })) as unknown as typeof fetch;

    try {
      const result = await execRemoteCommand(target, "ls");
      expect(result).toEqual({
        status: 503,
        output: "backend unavailable",
        exitCode: null,
        completed: false,
        timedOut: false,
        quiesced: false,
        sessionClosed: false,
        truncated: false,
      });
    } finally {
      log.mockRestore();
    }
  });
});
