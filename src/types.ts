/* ---------- 后端 DTO（与 src-tauri/src/models 对应） ---------- */

/** 目录组 */
export interface Group {
  id: number
  parent_id: number
  name: string
  /** 路径枚举，如 "/1/3/" */
  path: string
  level: number
  is_del: number
  created_at?: string | null
  updated_at?: string | null
}

export interface GroupCreate {
  parent_id: number
  name: string
}

export interface GroupUpdate {
  name?: string
  parent_id?: number
}

/** 连接协议 */
export type HostProtocol = 'ssh' | 'telnet' | 'serial'

/** 主机（不含密文字段） */
export interface Host {
  id: number
  gid: number
  name: string
  icon?: string | null
  color?: string | null
  addr: string
  /** 后端 port 是 string */
  port: string
  username: string
  desc?: string | null
  is_del: number
  /** 私钥文件路径（明文存储，前端可见） */
  private_key_path?: string | null
  /** 是否已配置私钥 passphrase（后端不回传内容，仅用于表单展示判断可省） */
  key_passphrase?: string | null
  /** 连接协议：ssh（默认）/ telnet / serial */
  protocol: HostProtocol
  /** 串口波特率（仅 protocol=serial） */
  baud_rate?: number | null
  /** 串口数据位（仅 protocol=serial） */
  data_bits?: number | null
  /** 串口停止位（仅 protocol=serial） */
  stop_bits?: number | null
  /** 串口校验：none/odd/even（仅 protocol=serial） */
  parity?: string | null
  /** 串口流控：none/software/hardware（仅 protocol=serial） */
  flow_control?: string | null
  /** SSH keepalive 间隔（秒），null 使用默认 30s */
  keepalive_interval?: number | null
  /** SSH 不活动超时（秒），null 使用默认 120s */
  inactivity_timeout?: number | null
  /** 终端 idle 发送空字符间隔（秒），0 或 null 表示不发送 */
  idle_send_interval?: number | null
  /** 跳板机主机 id（仅 SSH，仅支持一级） */
  jump_host_id?: number | null
  /** 连接建立后自动执行的命令（终端 ready 后注入；空/缺省不执行） */
  connect_command?: string | null
  /** tmux 集成：连接就绪后自动 tmux new -A [-s 会话名]；bastion 会话恒为 false */
  tmux_enabled?: boolean
  /** tmux 会话名；空/缺省用 tmux 默认会话 */
  tmux_session?: string | null
  /** 堡垒机（交互网关）模式：登录后经菜单选择目标主机；跳过遥测钩子注入 */
  bastion?: boolean
  created_at?: string | null
  updated_at?: string | null
}

/** 联表查询返回（with_group=1） */
export interface HostWithGroup extends Host {
  group_name?: string | null
  parent_gid?: number | null
}

export interface HostCreate {
  gid: number
  name: string
  icon?: string | null
  color?: string | null
  addr: string
  port: string
  username: string
  password?: string | null
  desc?: string | null
  private_key?: string | null
  private_key_path?: string | null
  /** 私钥 passphrase（明文入参，后端加密落盘；空串按未设置处理） */
  key_passphrase?: string | null
  protocol?: HostProtocol
  baud_rate?: number | null
  data_bits?: number | null
  stop_bits?: number | null
  parity?: string | null
  flow_control?: string | null
  keepalive_interval?: number | null
  inactivity_timeout?: number | null
  idle_send_interval?: number | null
  jump_host_id?: number | null
  /** 堡垒机（交互网关）模式（仅 SSH；缺省 false） */
  bastion?: boolean
  connect_command?: string | null
  /** tmux 集成开关（仅 SSH；缺省 false；bastion 时后端强制 false） */
  tmux_enabled?: boolean
  /** tmux 会话名（空/缺省用 tmux 默认会话） */
  tmux_session?: string | null
}

export interface HostUpdate {
  gid?: number
  name?: string
  icon?: string | null
  color?: string | null
  addr?: string
  port?: string
  username?: string
  password?: string | null
  desc?: string | null
  private_key?: string | null
  private_key_path?: string | null
  /** 私钥 passphrase（明文入参，后端加密落盘）；编辑表单仅在有输入时发送，缺省 = 不修改 */
  key_passphrase?: string | null
  protocol?: HostProtocol
  baud_rate?: number | null
  data_bits?: number | null
  stop_bits?: number | null
  parity?: string | null
  flow_control?: string | null
  keepalive_interval?: number | null
  inactivity_timeout?: number | null
  idle_send_interval?: number | null
  /** 显式传 null 表示清除跳板机配置 */
  jump_host_id?: number | null
  /** 堡垒机（交互网关）模式（仅 SSH；缺省 false） */
  bastion?: boolean
  /** 缺省 = 不修改；显式传 null 表示清除 */
  connect_command?: string | null
  /** tmux 集成开关；缺省 = 不修改 */
  tmux_enabled?: boolean
  /** tmux 会话名；缺省 = 不修改；显式传 null 表示清除（用 tmux 默认会话） */
  tmux_session?: string | null
}

/** 从 ~/.ssh/config 解析出的主机条目 */
export interface SshConfigHost {
  name: string
  addr: string
  port: string
  username?: string | null
  identity_file?: string | null
}

/* ---------- SFTP DTO ---------- */

export interface SftpFile {
  file_name: string
  /** "dir" | "file" | "symlink" | "other" */
  file_type: string
  full_path: string
  link_path?: string | null
  /** 隐藏/系统条目（Windows FILE_ATTRIBUTE_HIDDEN/SYSTEM，Unix 点开头），showHidden=false 时过滤 */
  hidden?: boolean
  /** 人类可读大小，如 "12.34 K" */
  size: string
  size_bytes?: number
  user: string
  group: string
  permissions: string
  /** Unix 秒级时间戳 */
  atime?: number | null
  mtime?: number | null
}

export interface SftpListResp {
  sid: string
  path: string
  files: SftpFile[]
}

/** OS 拖放 / webkitdirectory 收集到的单个文件条目
 *  relPath 形如 "myfolder/sub/a.txt"（顶层文件为纯文件名） */
export interface OsDropEntry {
  file: File
  relPath: string
}

/** OS 拖放收集到的顶层文件夹（含递归展开后的条目） */
export interface OsDropFolder {
  name: string
  entries: OsDropEntry[]
}

/** 上传 / 下载任务的 UI 状态 */
export type TransferStatus = 'pending' | 'running' | 'done' | 'error' | 'cancelled'

export interface TransferTask {
  id: string
  sid: string
  /** 远端路径或本地文件名 */
  filename: string
  /** 远端目录（上传时） */
  remoteDir?: string
  /** 字节 */
  total: number
  loaded: number
  status: TransferStatus
  error?: string
  controller?: AbortController
  startedAt: number
  /** 失败重试：复用同一任务对象重跑传输（创建任务时闭包注入） */
  retry?: () => void
}

/* ---------- 前端运行时类型 ---------- */

/** 主机树节点（前端展示用） */
export interface HostNode {
  /** 唯一 key（folder-{id} / host-{id}） */
  key: string
  label: string
  type: 'folder' | 'host'
  /** group / host 的真实 id（folder=group.id, host=host.id） */
  id: number
  /** host 节点附带的字段 */
  host?: string
  port?: string
  username?: string
  icon?: string | null
  color?: string | null
  desc?: string | null
  gid?: number
  /** 连接协议：ssh / telnet / serial */
  protocol?: HostProtocol
  /** folder 节点附带的字段 */
  parentId?: number
  level?: number
  children?: HostNode[]
}

/** 终端 Tab */
export interface TerminalTab {
  key: string
  title: string
  /** tab 类型；省略视为 'ssh'（兼容旧持久化数据） */
  kind?: 'ssh' | 'local' | 'telnet' | 'serial'
  /** 关联的主机 id（仅远程 tab 有） */
  hostId?: number
  /** 后端会话 id（来自 WebSocket 首帧 ready） */
  sid?: string
  /** 主机节点 key（用于在树中定位） */
  hostKey?: string
  /** host.icon 文件名（来自 ~/.ashell/icons），用于 tab 与树中显示自定义图标 */
  icon?: string | null
  /** 主机自定义颜色（CSS 颜色值，如 "#6d5ae8"；为空时界面回退到主题强调色 var(--ashell-primary)），用于 tab 激活态着色 */
  color?: string | null
  /** 连接状态 */
  status?: 'connecting' | 'connected' | 'closed' | 'error'
  /** 本 tab 是否建立过会话（收到过 ready）。运行时状态，不持久化：
   *  "连接断开时自动关闭标签" 策略只对建立过的会话生效，
   *  从未连上的失败（服务器拒绝/超时等）保留标签页展示错误 */
  everConnected?: boolean
  /** 本地 PTY tab 使用的 shell 名（powershell/pwsh/cmd/bash/zsh/...）。 */
  shell?: string | null
  /** 本地 PTY tab 的启动命令覆盖（整条命令行含参数）；空 = 跟随平台默认解析。 */
  shellCommand?: string | null
  /** 本地 PTY tab 的初始工作目录（自定义启动项指定）；后端校验存在后生效，空 = 家目录。 */
  initialCwd?: string | null
  /** 终端当前工作目录（本地 shell 由后端注入 OSC 9;9 上报，远程依赖用户 shell 集成；驱动本地文件抽屉与 SFTP 远程栏目录跟随；不持久化） */
  cwd?: string
  /** 主机展示信息（断线重连时复用） */
  hostInfo?: {
    addr: string
    port: string
    username: string
  }
}

export interface ProcessStep {
  type: 'tool_call' | 'tool_ret'
  /** 已渲染好的 markdown 片段 */
  content: string
  /** 仅 tool_call 有；用于折叠态预览 */
  toolName?: string
  /** 工具命令原文（tool_call）：活动行展开体直接渲染代码块 */
  command?: string
  /** 无命令工具的参数 JSON（tool_call）：如 Read 的 {file_path} */
  argsJson?: string
  /** 工具输出原文（tool_ret）：活动行展开体直接渲染代码块 */
  output?: string
  /**
   * 工具关联 id（[AITOOL]/[TOOL_RET] 帧可选携带）：调用行与结果行配对。
   * 调用行尚无对应结果行且轮次仍在进行时，渲染"运行中"状态。
   */
  toolCallId?: string
  /** 仅 tool_ret 有：工具失败结果（拒绝执行/命令失败等），渲染失败样式 */
  isError?: boolean
  time: string
}

/** 单轮对话的 token 用量统计（sidecar [AI_USAGE] 帧） */
export interface AiUsageStats {
  /** 本轮输入 token（不含缓存命中/写入部分） */
  input: number
  /** 本轮输出 token */
  output: number
  /** 缓存读取 token */
  cacheRead: number
  /** 缓存写入 token */
  cacheWrite: number
  /** 本轮成本（美元） */
  cost?: number
  /** 轮末上下文占用 token 估算 */
  contextTokens?: number
  /** 模型上下文窗口大小 */
  contextWindow?: number
  /** 上下文占用百分比（0-100+） */
  contextPercent?: number
}

/** 上下文压缩事件（sidecar [AI_COMPACT] 帧） */
export interface AiCompactInfo {
  trigger: 'manual' | 'auto'
  tokensBefore: number
  tokensAfter?: number
  /** 压缩摘要正文（pi 引擎可提供；claude CLI 无） */
  summary?: string
}

/** 审批请求的结构化载荷：[TOOL_CONFIRM] 生成，渲染为审批卡片并回写状态 */
export interface MessageApproval {
  command?: string
  /** sidecar 静态检测命中的风险说明（可空：模型主动请求确认时没有） */
  riskReason?: string
  question: string
  status: 'pending' | 'allowed' | 'denied'
}

/** 选择题的结构化载荷：[AI_ASKUSERQUESTION] 生成，渲染为可点选的选项卡片 */
export interface MessageAskUser {
  title: string
  /** 选项文案（sidecar askUser 约定 "N. label - desc" 格式） */
  items: string[]
  tips?: string
  /** 多选题：可勾选多项后显式提交（答复为逗号分隔序号，sidecar 解析为 label 列表） */
  multiSelect?: boolean
  /** 多选题当前勾选的序号（1 起始，与答复协议一致）：提交前暂存 */
  pending?: number[]
  /** 已选择的序号（1 起始，多选逗号分隔）：防重复应答 */
  answered?: string
}

export interface ChatMessage {
  id: number
  role: 'user' | 'assistant'
  content: string
  time: string
  /** 创建时刻（epoch ms）：活动组耗时计算用；旧持久化消息可能缺失 */
  ts?: number
  isStreaming?: boolean
  /** 标记为"中间过程"消息：聚合 AITOOL/TOOL_RET，渲染为可折叠块 */
  isProcess?: boolean
  processSteps?: ProcessStep[]
  /** 标记为 thinking 消息：渲染为可折叠的思考过程块 */
  thinking?: boolean
  /** 审批请求：渲染为卡片（命令 + 风险 + 允许/拒绝），非普通 markdown */
  approval?: MessageApproval
  /** 选择题请求：渲染为可点选的选项卡片，点击序号直接应答 */
  askUser?: MessageAskUser
  /** 本轮 token 用量统计（仅 assistant 消息，轮末 [AI_USAGE] 帧附着） */
  usage?: AiUsageStats
  /** 消息来源标记（"weixin" = 微信远程答复注入，[AI_USER_MSG] 帧携带） */
  source?: string
  /** 导入历史文件名：导入勾选"纳入 AI 上下文"后渲染为文件 chip（内容为空，不参与噪声过滤） */
  importFile?: string
}

/* ---------- 主机图标资源（/api/icons） ---------- */

/** AI 历史会话列表项（Rust list_ai_sessions 返回） */
export interface AiSessionMeta {
  /** 文件绝对路径（回放读取用） */
  path: string
  /** 归档时间（epoch ms） */
  archived_at: number
  /** 修改时间展示串（YYYY-MM-DD HH:mm） */
  archived_at_text: string
  /** 主机名（导出 JSON 的 host 字段） */
  host: string
  /** 终端会话 ssid（导出 JSON 的 ssid 字段） */
  ssid: string
  /** 首条用户提问摘要 */
  title: string
  /** 最后一条用户提问摘要（与首条相同时为空，用于区分相似会话） */
  last: string
  /** 消息条数 */
  count: number
}

export interface IconItem {
  /** 文件名（含扩展名），即 host.icon 字段 */
  name: string
  /** MIME，如 image/png */
  mime: string
  size: number
  /** Unix 秒级修改时间，用于前端缓存失效（URL 拼 ?v=mtime） */
  mtime: number
}

/* ---------- API 信息（来自 invoke("get_api_info")） ---------- */

export interface ApiInfo {
  addr: string
  token: string
  base_url: string
  ws_url: string
}

/* ---------- 主机系统信息（/api/ssh/sysinfo） ---------- */

export interface DiskUsage {
  filesystem: string
  mount: string
  total_bytes: number
  used_bytes: number
  /** 硬盘型号，匹配不到时缺省 */
  model?: string
  /** 卷名（macOS，如 "Macintosh HD"），取不到时缺省 */
  label?: string
}

export interface NicStat {
  name: string
  /** 累计字节，需前端做差分得到速率 */
  rx_bytes: number
  tx_bytes: number
}

export interface ProcStat {
  pid: number
  user: string
  /** 0 - 100，单核归一后的 CPU 百分比（与 ps pcpu 一致） */
  cpu_percent: number
  /** 0 - 100 */
  mem_percent: number
  /** 仅在 BusyBox /proc 采集路径下提供：CPU 累计时间（秒） */
  cpu_time_secs?: number
  /** 仅在 BusyBox /proc 采集路径下提供：RSS（KB） */
  mem_rss_kb?: number
  command: string
}

export interface TempZone {
  /** 展示名：传感器 label 或 thermal_zone type */
  label: string
  /** 摄氏度 */
  temp_c: number
}

export interface GpuInfo {
  /** 卡序号：昇腾为 NPU 编号，NVIDIA/AMD 为枚举序号 */
  index: number
  /** "nvidia" / "amd" / "ascend" */
  vendor: string
  name: string
  /** 0 - 100；不支持读取时为 0 */
  util_percent: number
  mem_used_mb: number
  mem_total_mb: number
  /** 摄氏度；不支持读取时为 0 */
  temp_c: number
  /** 实时功耗（W）；读不到时缺省 */
  power_watts?: number
  /** 功耗上限（W）；无上限概念时缺省 */
  power_limit_watts?: number
  /** 风扇转速百分比 0-100；不支持读取时缺省 */
  fan_percent?: number
  /** 风扇转速（RPM）；仅 sysfs 暴露 tach 时有值（AMD） */
  fan_rpm?: number
  /** NVIDIA 性能状态（P0-P12） */
  perf_state?: string
  /** PCIe 链路（如 "Gen4 x16"） */
  pcie?: string
  /** 健康状态（昇腾 OK/Warning/Error）；非 OK 时前端展示告警徽标 */
  health?: string
  /** GPU 核心数（macOS，如 Apple M4 的 10 核心），取不到时缺省 */
  cores?: number
}

export interface SysInfo {
  hostname: string
  os_pretty: string
  kernel: string
  /** 系统架构（uname -m），如 "x86_64" / "aarch64" */
  arch: string
  uptime_secs: number
  /** 0 - 100 */
  cpu_percent: number
  cpu_cores: number
  /** CPU 型号，取不到时为空串 */
  cpu_model: string
  mem_total_kb: number
  mem_used_kb: number
  /** 内存类型（如 "DDR4"），dmidecode 不可用时为空 */
  mem_type: string
  /** 内存频率（如 "3200 MT/s"），dmidecode 不可用时为空 */
  mem_speed: string
  /** 已插入内存条数，未知时为 0 */
  dimm_count: number
  swap_total_kb: number
  swap_used_kb: number
  disks: DiskUsage[]
  /** 累计字节（所有网卡合计），需前端做差分得到速率 */
  net_rx_bytes: number
  net_tx_bytes: number
  /** 各网卡明细（不含 lo / docker* / br-* / veth*） */
  nics: NicStat[]
  /** 按 CPU 占用排序的前 5 个进程 */
  top_cpu: ProcStat[]
  /** 按内存占用排序的前 5 个进程 */
  top_mem: ProcStat[]
  /** 温度传感器读数，无传感器时为空数组 */
  temps: TempZone[]
  /** 显卡信息，无显卡 / 无驱动时为空数组 */
  gpus: GpuInfo[]
  /** 机型名称（macOS，如 "Mac mini"），取不到时缺省 */
  model_name?: string
  /** 型号标识符（macOS hw.model，如 "Mac16,10"），取不到时缺省 */
  model_id?: string
  /** 性能核数（Apple Silicon），取不到时缺省 */
  cpu_perf_cores?: number
  /** 能效核数（Apple Silicon），取不到时缺省 */
  cpu_eff_cores?: number
  /** 系统完整性保护（macOS SIP）是否启用，取不到时缺省 */
  sip_enabled?: boolean
}

/** 端口转发类型 */
export type ForwardKind = 'local' | 'remote' | 'dynamic'

/** 端口转发规则（与后端 service::forward::ForwardRule 对齐） */
export interface ForwardRule {
  id: string
  sid: string
  kind: ForwardKind
  bindAddr: string
  bindPort: number
  destHost: string | null
  destPort: number | null
  status: string
  err: string | null
  rxBytes: number
  txBytes: number
}

/** 创建端口转发的入参 */
export interface ForwardCreate {
  sid: string
  kind: ForwardKind
  bindAddr: string
  bindPort: number
  destHost?: string | null
  destPort?: number | null
}

/** tmux 会话（与后端 service::tmux::TmuxSession 对齐） */
export interface TmuxSessionInfo {
  name: string
  windows: number
  attached: number
  /** 会话创建时间（unix 秒） */
  created: number
}

/* ---------- AI 供应商（纯端点定义，与 sidecar 引擎解耦） ---------- */

export interface AiProvider {
  id: string
  name: string
  api_type: string
  base_url: string
  api_key: string
  model_ids: string
  /** 禁用的候选模型 ID（逗号分隔，model_ids 的子集）；空串 = 全部启用 */
  disabled_model_ids: string
  sort_order: number
  is_del: boolean
  created_at?: string | null
  updated_at?: string | null
}

export interface AiProviderCreate {
  name: string
  api_type?: string
  base_url?: string
  api_key?: string
  model_ids?: string
  disabled_model_ids?: string
}

export interface AiProviderUpdate {
  name?: string
  api_type?: string
  base_url?: string
  api_key?: string
  model_ids?: string
  disabled_model_ids?: string
}

/* ---------- AI 引擎（sidecar）配置 ---------- */

export interface AiEngine {
  engine: string
  provider_id: string | null
  active_model_id: string
  thinking_level: string
  /** 输入上下文窗口（token 数；空串 = 模型默认，仅 pi 生效） */
  context_window: string
  /** 单次输出上限（token 数；空串 = 模型默认，仅 pi 生效） */
  max_tokens: string
  /** 上下文保留对话轮数上限（空串 = 不限制，仅 pi 生效） */
  max_rounds: string
  /** AI 流式输出开关（'1' = 开启，空串/'0' = 关，两引擎通用） */
  streaming: string
  updated_at?: string | null
}

export interface AiEngineUpdate {
  provider_id?: string | null
  active_model_id?: string
  thinking_level?: string
  context_window?: string
  max_tokens?: string
  max_rounds?: string
  streaming?: string
}

export interface AiEnginesState {
  active_engine: string
  engines: AiEngine[]
}

/* ---------- AI 常用语 ---------- */

export interface QuickPhrase {
  id: number
  content: string
  sort_order: number
  created_at: string | null
}

export interface QuickPhraseCreate {
  content: string
}

/* ---------- 模板命令 ---------- */

export interface CommandTemplate {
  id: number
  title: string
  command: string
  description: string | null
  sort_order: number
  created_at: string | null
}

export interface CommandTemplateCreate {
  title: string
  command: string
  description?: string | null
}

export interface CommandTemplateUpdate {
  title?: string
  command?: string
  description?: string | null
}
