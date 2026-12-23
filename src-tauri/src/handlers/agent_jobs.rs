//! Agent 侧后台长任务（`/api/agent/jobs*`，复用 `exec` 能力位）。
//!
//! exec 通道有 120s 超时、4MiB 输出硬上限，超时后远端进程还在跑但输出再也接不回来。
//! 后台任务换个思路：把命令包成 `nohup sh -c '… > 日志 2>&1' &` 在远端脱离会话，
//! 日志、退出码、pid 都落在远端文件上——**服务端不存任何状态**，job 由
//! 「会话 sid + workdir + job id」定位，AShell 重启不影响远端进程，列出 / 状态 /
//! 日志都是对远端的一次普通 exec。
//!
//! 代价与纪律：
//! - 包装会绕过段首锚定的危险检测（`nohup rm -rf /` 以前能直接放行），所以
//!   **原始命令与最终下发的完整命令行各过一次** [`guard_dangerous`]，且
//!   `detect_danger` 已剥 `nohup` / `setsid` / `sh -c` 包装（见 `service::agent`）。
//! - job 的远端文件不会自动清理：`--workdir` 交给调用方，删不删自己决定。
//! - `job-kill` 只 KILL 掉记录的 shell pid，命令派生的子进程可能存活。

use std::time::Duration;

use axum::extract::{Query, State};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::errors::{AppError, AppResult};
use crate::handlers::agent::{audit, danger_allowed, guard_dangerous, require_exec};
use crate::handlers::ApiResponse;
use crate::middleware::agent_auth::AgentPrincipal;
use crate::models::Host;
use crate::service::{
    self, agent as agent_svc, agent_token, sftp as sftp_svc, ssh as ssh_svc, AppState,
};

/// 启动命令只需 mkdir + setsid，但要给内层 sh 留写 pid 文件的时间
const JOB_START_TIMEOUT: Duration = Duration::from_secs(15);
/// 状态 / 日志 / 取消都是一次小 exec
const JOB_CTRL_TIMEOUT: Duration = Duration::from_secs(10);
/// 日志单次读取上限（`tail -c`），必须远低于 exec 通道 4MiB 的硬报错线
const JOB_LOG_CAP: usize = 200_000;
const JOB_LOG_CAP_MAX: usize = 1_000_000;
/// 缺省 workdir（远端家目录下的固定位置；`~` 由远端 shell 展开，不能加引号）
const DEFAULT_WORKDIR: &str = "~/.ashell-jobs";

// ── 入参 / 出参 ──

#[derive(Debug, Deserialize)]
pub struct StartJobReq {
    pub sid: String,
    pub cmd: String,
    /// 远端目录（绝对路径或 `~/...`）；缺省 `~/.ashell-jobs`
    pub workdir: Option<String>,
    /// 放行危险命令护栏，语义同 `ExecReq::allow_dangerous`（仅全局访问令牌生效）
    #[serde(default)]
    pub allow_dangerous: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct JobStartResp {
    pub job_id: String,
    pub workdir: String,
    pub log_path: String,
    pub pid_path: String,
    pub exit_path: String,
    /// 记录的 shell pid；起不来时为 null
    pub pid: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct JobListQuery {
    pub sid: String,
    pub workdir: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct JobListEntry {
    pub job_id: String,
    /// true = `.exit` 已落盘（命令结束；退出码见 status）
    pub finished: bool,
}

#[derive(Debug, Deserialize)]
pub struct JobCtrlQuery {
    pub sid: String,
    pub workdir: Option<String>,
    pub job: String,
}

#[derive(Debug, Serialize)]
pub struct JobStatusResp {
    pub job_id: String,
    /// `running`（pid 存活）/ `done`（`.exit` 已落盘）/ `gone`（既无退出码也无存活 pid）
    pub state: &'static str,
    pub exit_code: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct JobLogsQuery {
    pub sid: String,
    pub workdir: Option<String>,
    pub job: String,
    /// 本次最多返回多少字节（默认 200000，上限 1000000）
    pub bytes: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct JobLogsResp {
    pub job_id: String,
    pub size: u64,
    pub output: String,
    /// true = 只返回了末尾一部分
    pub truncated: bool,
}

#[derive(Debug, Deserialize)]
pub struct KillJobReq {
    pub sid: String,
    pub workdir: Option<String>,
    pub job: String,
}

// ── 内部辅助 ──

/// 校验 exec 能力位 + 会话归属 + 主机范围（与 exec 同一纪律）
async fn prepare(state: &AppState, principal: &AgentPrincipal, sid: &str) -> AppResult<Host> {
    if let Err(e) = require_exec(principal) {
        audit(
            state,
            principal,
            None,
            Some(sid),
            String::new(),
            None,
            "denied",
            Some("exec capability required"),
        )
        .await;
        return Err(e);
    }

    agent_svc::reap_idle(&state.db).await;
    let sess = agent_svc::get_owned(sid, principal.token_id)
        .await
        .ok_or_else(|| AppError::NotFound(format!("agent session {sid}")))?;
    let host = service::host::get_by_id(&state.db, sess.host_id).await?;
    if !principal.is_global
        && !agent_token::host_in_scope(&state.db, &principal.scopes, host.id, host.gid).await?
    {
        audit(
            state,
            principal,
            Some(&host),
            Some(sid),
            String::new(),
            None,
            "denied",
            Some("host out of scope"),
        )
        .await;
        return Err(AppError::Forbidden(format!(
            "host {} is not in this token's scope",
            host.id
        )));
    }
    Ok(host)
}

/// workdir 白名单：绝对路径或 `~/...`，只允许文件名安全字符。
///
/// 不做 shell 转义而是直接限制字符集——`~` 必须裸写（引号会挡住远端展开），
/// 与其「部分转义」，不如把字符集收死。
fn validate_workdir(workdir: Option<&str>) -> AppResult<String> {
    let wd = match workdir.map(str::trim).filter(|s| !s.is_empty()) {
        Some(w) => w,
        None => DEFAULT_WORKDIR,
    };
    let rooted = wd.starts_with('/') || wd == "~" || wd.starts_with("~/");
    let safe = wd
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '~'));
    if !rooted || !safe || wd.contains("..") {
        return Err(AppError::BadRequest(
            "workdir must be an absolute path or ~/... using only letters, digits, -, _, /, ."
                .into(),
        ));
    }
    Ok(wd.to_string())
}

/// job id 只由服务端生成（uuid 去连字符），控制命令里的路径拼接才安全
fn validate_job_id(job: &str) -> AppResult<()> {
    if job.is_empty() || !job.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(AppError::BadRequest(format!("invalid job id: {job}")));
    }
    Ok(())
}

/// 启动命令：`nohup sh -c '<inner>' > 日志 2>&1 < /dev/null &`。
///
/// 不用 `setsid`：那是 util-linux 的命令，macOS / BSD 上没有（e2e 实测启动失败），
/// `nohup`（忽略 SIGHUP）就是 POSIX 通用写法。内层先落 pid 文件再跑用户命令、
/// 结束时落退出码；外层轮询 pid 文件把它带回来。整条命令**必须**再过一次护栏
/// （包装会改变段首，详见模块注释）。
fn build_start_command(wd: &str, job_id: &str, cmd: &str) -> String {
    let log = format!("{wd}/{job_id}.log");
    let pid = format!("{wd}/{job_id}.pid");
    let exit = format!("{wd}/{job_id}.exit");
    // 退出码用 EXIT trap 落盘而不是 `; echo $?`：`exit 3` 这类命令会直接结束包装 shell，
    // 顺序 echo 永远执行不到（e2e 实测 status 误报 gone）；trap 在 shell 退出时兜住。
    // `{cmd}` 不加花括号组：组会多一层子 shell，job-kill 时 TERM 打不到真正在跑的命令。
    let inner = format!("echo $$ > {pid}; trap 'echo $? > {exit}' EXIT; {cmd}");
    // inner 经 sh_quote 单引号转义后交给 `sh -c`，用户命令里的引号 / $() 原样保留语义
    let quoted = sftp_svc::sh_quote(&inner);
    // 注意必须用换行分隔语句，不能写 `mkdir && cd && nohup ... &`：shell 里 `&` 作用于
    // 整条 && 列表，会后台拉起一个继承通道 stdout/stderr 的子 shell，OpenSSH 等子进程
    // 管道关闭才发 EOF/Close，外层 job-start 就被迫等到超时（Linux ash 沙箱实测 15s 超时）。
    // 拆开后 `&` 只作用于单条已重定向的 nohup，子进程不持有任何通道管道。
    format!(
        "mkdir -p {wd} || exit 1\n\
         cd {wd} || exit 1\n\
         nohup sh -c {quoted} > {log} 2>&1 < /dev/null &\n\
         for i in 1 2 3 4 5 6 7 8 9 10; do [ -f {pid} ] && break; sleep 0.1; done\n\
         cat {pid} 2>/dev/null || echo none"
    )
}

/// 启动命令的 stdout → pid（`none` / 非数字 = 没起来）
fn parse_start_output(stdout: &str) -> Option<u64> {
    stdout.trim().lines().last()?.trim().parse().ok()
}

fn parse_exit_code(exit: &str) -> Option<i64> {
    exit.trim().parse().ok()
}

// ── Handlers ──

/// `POST /api/agent/jobs` — 在远端启动一个脱离会话的后台任务
pub async fn start(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Json(req): Json<StartJobReq>,
) -> AppResult<Json<ApiResponse<JobStartResp>>> {
    let host = prepare(&state, &principal, &req.sid).await?;

    let cmd = req.cmd.trim().to_string();
    if cmd.is_empty() {
        return Err(AppError::BadRequest("cmd cannot be empty".into()));
    }
    let wd = validate_workdir(req.workdir.as_deref())?;
    let job_id = uuid::Uuid::new_v4().simple().to_string();

    // 护栏放行口径与 exec 完全一致：Agent 令牌看令牌自身 allow_dangerous 开关；
    // 全局令牌看本次请求是否显式 allow_dangerous=true（需用户先同意）
    let allow_dangerous = danger_allowed(&principal, req.allow_dangerous);
    guard_dangerous(
        &state,
        &principal,
        Some(&host),
        &req.sid,
        &cmd,
        allow_dangerous,
    )
    .await?;

    let wrapped = build_start_command(&wd, &job_id, &cmd);
    // 包装后的完整命令行再过一次：包装词不能成为绕过检测的掩护
    guard_dangerous(
        &state,
        &principal,
        Some(&host),
        &req.sid,
        &wrapped,
        allow_dangerous,
    )
    .await?;

    let client = ssh_svc::get_client(&req.sid).await?;
    let outcome = client
        .execute_with_timeout(&wrapped, JOB_START_TIMEOUT)
        .await;
    let result = match outcome {
        Ok(r) if !r.timed_out => {
            let pid = parse_start_output(&r.stdout);
            if pid.is_none() {
                Err(AppError::Ssh(format!(
                    "job failed to start (workdir {wd}); stderr: {}",
                    r.stderr.trim()
                )))
            } else {
                Ok((r, pid))
            }
        }
        Ok(r) => Err(AppError::Ssh(format!(
            "job start timed out after {}s; the command may still be running: {}",
            JOB_START_TIMEOUT.as_secs(),
            r.stderr.trim()
        ))),
        Err(e) => Err(e),
    };

    match &result {
        Ok((_, Some(pid))) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&req.sid),
                cmd.clone(),
                None,
                "ok",
                Some(format!("job {job_id} started (pid {pid}, workdir {wd})")),
            )
            .await;
        }
        Ok((_, None)) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&req.sid),
                cmd.clone(),
                None,
                "error",
                Some(format!("job {job_id} failed to start")),
            )
            .await;
        }
        Err(e) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&req.sid),
                cmd.clone(),
                None,
                "error",
                Some(e.to_string()),
            )
            .await;
        }
    }

    let (_, pid) = result?;
    let resp = JobStartResp {
        job_id: job_id.clone(),
        workdir: wd.clone(),
        log_path: format!("{wd}/{job_id}.log"),
        pid_path: format!("{wd}/{job_id}.pid"),
        exit_path: format!("{wd}/{job_id}.exit"),
        pid,
    };
    Ok(ApiResponse::ok(resp))
}

/// `GET /api/agent/jobs?sid=&workdir=` — 列 workdir 下的任务（`.log` 文件即任务）
pub async fn list(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Query(q): Query<JobListQuery>,
) -> AppResult<Json<ApiResponse<Vec<JobListEntry>>>> {
    let host = prepare(&state, &principal, &q.sid).await?;
    let wd = validate_workdir(q.workdir.as_deref())?;

    let command = format!("ls -1 {wd} 2>/dev/null");
    let client = ssh_svc::get_client(&q.sid).await?;
    let outcome = client
        .execute_with_timeout(&command, JOB_CTRL_TIMEOUT)
        .await;
    let stdout = match outcome {
        Ok(r) if !r.timed_out => r.stdout,
        Ok(_) => return Err(AppError::Ssh("job list timed out".into())),
        Err(e) => {
            audit(
                &state,
                &principal,
                Some(&host),
                Some(&q.sid),
                String::new(),
                None,
                "error",
                Some(e.to_string()),
            )
            .await;
            return Err(e);
        }
    };

    let names: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let out = names
        .iter()
        .filter_map(|n| n.strip_suffix(".log"))
        .map(|id| JobListEntry {
            job_id: id.to_string(),
            finished: names.contains(&format!("{id}.exit").as_str()),
        })
        .collect();

    Ok(ApiResponse::ok(out))
}

/// `GET /api/agent/jobs/status?sid=&workdir=&job=` — 查单个任务状态
pub async fn status(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Query(q): Query<JobCtrlQuery>,
) -> AppResult<Json<ApiResponse<JobStatusResp>>> {
    let host = prepare(&state, &principal, &q.sid).await?;
    let wd = validate_workdir(q.workdir.as_deref())?;
    validate_job_id(&q.job)?;

    let exit = format!("{wd}/{}.exit", q.job);
    let pid = format!("{wd}/{}.pid", q.job);
    let command = format!(
        "if [ -f {exit} ]; then printf 'done '; cat {exit}; \
         elif [ -f {pid} ] && kill -0 \"$(cat {pid} 2>/dev/null)\" 2>/dev/null; then echo running; \
         else echo gone; fi"
    );
    let stdout = run_ctrl(&state, &principal, &host, &q.sid, &command).await?;

    let mut state_str = "gone";
    let mut exit_code = None;
    let trimmed = stdout.trim();
    if let Some(code) = trimmed.strip_prefix("done ") {
        state_str = "done";
        exit_code = parse_exit_code(code);
    } else if trimmed == "running" {
        state_str = "running";
    }
    Ok(ApiResponse::ok(JobStatusResp {
        job_id: q.job,
        state: state_str,
        exit_code,
    }))
}

/// `GET /api/agent/jobs/logs?sid=&workdir=&job=&bytes=` — 读任务日志（远端 `tail -c`）
pub async fn logs(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Query(q): Query<JobLogsQuery>,
) -> AppResult<Json<ApiResponse<JobLogsResp>>> {
    let host = prepare(&state, &principal, &q.sid).await?;
    let wd = validate_workdir(q.workdir.as_deref())?;
    validate_job_id(&q.job)?;
    let cap = q
        .bytes
        .unwrap_or(JOB_LOG_CAP as u32)
        .clamp(1, JOB_LOG_CAP_MAX as u32) as usize;

    let log = format!("{wd}/{}.log", q.job);
    // wc -c 是 BSD / GNU 通用写法；GNU 的 `stat -c%s` 在 macOS 上无效（e2e 实测 size 恒 0）
    let command = format!(
        "s=$(wc -c < {log} 2>/dev/null | tr -d ' ' || echo 0); echo \"__SIZE__ $s\"; tail -c {cap} {log}"
    );
    let stdout = run_ctrl(&state, &principal, &host, &q.sid, &command).await?;

    // 首行是 `__SIZE__ <n>`，其后是日志内容
    let (size, output) = match stdout.split_once('\n') {
        Some((first, rest)) => {
            let n = first
                .trim()
                .strip_prefix("__SIZE__ ")
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            (n, rest.to_string())
        }
        None => (0, String::new()),
    };

    Ok(ApiResponse::ok(JobLogsResp {
        job_id: q.job,
        size,
        truncated: size as usize > cap,
        output,
    }))
}

/// `POST /api/agent/jobs/kill` — KILL 掉任务记录的 shell pid（子进程可能存活）
pub async fn kill(
    State(state): State<AppState>,
    Extension(principal): Extension<AgentPrincipal>,
    Json(req): Json<KillJobReq>,
) -> AppResult<Json<ApiResponse<serde_json::Value>>> {
    let host = prepare(&state, &principal, &req.sid).await?;
    let wd = validate_workdir(req.workdir.as_deref())?;
    validate_job_id(&req.job)?;

    let pid = format!("{wd}/{}.pid", req.job);
    // SIGKILL 而非 SIGTERM：内层 shell 挂了 EXIT trap（负责落退出码），TERM 触发的
    // 退出也会写 exit 文件（实测把被杀任务误报成 done (exit 0)）；KILL 不触发 trap，
    // 被杀即 gone，与「自然结束 = done」语义清晰区分
    let command = format!("kill -9 \"$(cat {pid} 2>/dev/null)\" 2>/dev/null; echo ok");
    run_ctrl(&state, &principal, &host, &req.sid, &command).await?;

    audit(
        &state,
        &principal,
        Some(&host),
        Some(&req.sid),
        format!("job-kill {}", req.job),
        None,
        "ok",
        Some(format!("job {} terminated (SIGKILL)", req.job)),
    )
    .await;

    Ok(ApiResponse::ok(json!({
        "job_id": req.job,
        "killed": true,
    })))
}

/// 跑一条服务端生成的控制命令（固定模板 + 白名单参数，不再过护栏）
async fn run_ctrl(
    state: &AppState,
    principal: &AgentPrincipal,
    host: &Host,
    sid: &str,
    command: &str,
) -> AppResult<String> {
    let client = ssh_svc::get_client(sid).await?;
    match client.execute_with_timeout(command, JOB_CTRL_TIMEOUT).await {
        Ok(r) if !r.timed_out => Ok(r.stdout),
        Ok(_) => Err(AppError::Ssh("job control command timed out".into())),
        Err(e) => {
            audit(
                state,
                principal,
                Some(host),
                Some(sid),
                String::new(),
                None,
                "error",
                Some(e.to_string()),
            )
            .await;
            Err(e)
        }
    }
}
