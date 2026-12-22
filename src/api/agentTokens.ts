import { request } from './client'
import { isWeb } from '@/utils/platform'

/** 令牌授权范围（与后端 AgentScopes 一一对应） */
export interface AgentScopes {
  /** 授权目录 id，含整棵子树 */
  groups: number[]
  /** 单台主机白名单（gid = 0 的根目录主机只能走这里） */
  hosts: number[]
  /** 能力位：exec（执行命令）/ host_write（新增与修改主机）/ host_delete（删除与恢复主机）/ sftp（文件传输） */
  caps: string[]
  /** 是否放行危险命令检测命中的命令（默认 false = 拦截） */
  allow_dangerous: boolean
  /** 是否允许复用已激活的终端会话（默认 false = 终端不可见） */
  allow_terminal: boolean
}

export interface AgentToken {
  id: number
  name: string
  /** 令牌前缀，仅展示用 */
  prefix: string
  /** scopes 的 JSON 字符串（后端原样透出） */
  scopes: string
  expires_at: string | null
  last_used_at: string | null
  revoked_at: string | null
  created_at: string | null
  updated_at: string | null
}

export interface AgentTokenCreated {
  token: AgentToken
  /** 明文令牌：仅创建时返回一次 */
  plain: string
}

export interface AgentAuditLog {
  id: number
  token_id: number | null
  token_name: string | null
  host_id: number | null
  host_name: string | null
  host_addr: string | null
  sid: string | null
  command: string
  exit_status: number | null
  /** ok / denied / error / timeout / reaped */
  outcome: string
  detail: string | null
  created_at: string | null
}

export function listAgentTokens(): Promise<AgentToken[]> {
  return request<AgentToken[]>('/api/agent-tokens')
}

export function createAgentToken(input: {
  name: string
  scopes: AgentScopes
  expires_at?: string | null
  op_password: string
}): Promise<AgentTokenCreated> {
  return request<AgentTokenCreated>('/api/agent-tokens', {
    method: 'POST',
    json: input,
  })
}

export function updateAgentToken(
  id: number,
  input: {
    name?: string
    scopes?: AgentScopes
    /** 缺省 = 不修改；显式 null = 永不过期 */
    expires_at?: string | null
    op_password: string
  },
): Promise<AgentToken> {
  return request<AgentToken>(`/api/agent-tokens/${id}`, {
    method: 'PUT',
    json: input,
  })
}

/** 撤销令牌（软删除：请求立即失效，记录保留可再永久删除） */
export function revokeAgentToken(id: number, opPassword: string): Promise<AgentToken> {
  return request<AgentToken>(`/api/agent-tokens/${id}/revoke`, {
    method: 'POST',
    json: { op_password: opPassword },
  })
}

/** 永久删除已撤销的令牌（审计快照保留） */
/** CLI 是否已安装到 ~/.ashell/bin；仅桌面形态可用，Web 形态返回 null */
export async function checkCliInstalled(): Promise<string | null> {
  if (isWeb) return null
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<string | null>('check_cli_installed')
}

/** 一键安装与本应用同版本的 ashell-cli 到 ~/.ashell/bin；返回安装路径（仅桌面形态） */
export async function installCli(): Promise<string> {
  if (isWeb) throw new Error('CLI install is desktop-only')
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<string>('install_cli')
}

/** 技能文档是否已装到全局技能目录 ~/.agents/skills/ashell-cli/；仅桌面形态可用 */
export async function checkSkillInstalled(): Promise<string | null> {
  if (isWeb) return null
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<string | null>('check_skill_installed')
}

/** 安装到全局技能目录 ~/.agents/skills/ashell-cli/SKILL.md；返回落盘路径（仅桌面形态） */
export async function installSkillGlobal(): Promise<string> {
  if (isWeb) throw new Error('SKILL install is desktop-only')
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<string>('install_skill_global')
}

/** 安装到指定目录（按标准布局写入 <目录>/ashell-cli/SKILL.md）；返回落盘路径（仅桌面形态） */
export async function installSkillTo(destRoot: string): Promise<string> {
  if (isWeb) throw new Error('SKILL install is desktop-only')
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<string>('install_skill_to', { destRoot })
}

/** 把 ~/.ashell/bin 加入用户 PATH（幂等）；返回给用户看的状态文案（仅桌面形态） */
export async function addCliToPath(): Promise<string> {
  if (isWeb) throw new Error('CLI PATH setup is desktop-only')
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<string>('add_cli_to_path')
}

/** 查看/复制全局令牌（需操作密码）；`server` 是本机可用的服务地址（桌面端每次启动随机端口） */
export function revealGlobalToken(opPassword: string): Promise<{ token: string; server: string }> {
  return request<{ token: string; server: string }>('/api/global-token/reveal', {
    method: 'POST',
    json: { op_password: opPassword },
  })
}

/** 一键清空全部审计（需操作密码）；返回删除的条数 */
export function clearAgentAudit(opPassword: string): Promise<{ cleared: number }> {
  return request<{ cleared: number }>('/api/agent-audit', {
    method: 'DELETE',
    json: { op_password: opPassword },
  })
}

export function deleteAgentToken(id: number): Promise<AgentToken> {
  return request<AgentToken>(`/api/agent-tokens/${id}`, { method: 'DELETE' })
}

export function listAgentAudit(params?: {
  token_id?: number
  host_id?: number
  /** keyset 分页：取 id 小于该值的更早记录（首页不传） */
  before_id?: number
  limit?: number
}): Promise<AgentAuditLog[]> {
  return request<AgentAuditLog[]>('/api/agent-audit', { params })
}
