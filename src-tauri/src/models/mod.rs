use serde::{Deserialize, Serialize};

pub mod db;
pub use db::{init_pool, DbPool};

/// 目录组（邻接表 + 路径枚举）
#[allow(non_snake_case)]
#[derive(Debug, Default, sqlx::FromRow, Clone, Serialize, Deserialize)]
pub struct Group {
    pub id: i64,
    pub parent_id: i64,
    pub name: String,
    /// 路径枚举，如 "/1/3/" 表示该节点祖先链；根节点为 "/"
    pub path: String,
    pub level: i64,
    pub is_del: i64,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GroupCreate {
    pub parent_id: i64,
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct GroupUpdate {
    pub name: Option<String>,
    pub parent_id: Option<i64>,
}

/// 主机
#[allow(non_snake_case)]
#[derive(Debug, Default, sqlx::FromRow, Clone, Serialize, Deserialize)]
pub struct Host {
    pub id: i64,
    pub gid: i64,
    pub name: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub addr: String,
    pub port: String,
    pub username: String,
    /// 数据库中以 AES-GCM 密文存储；接口出参隐藏
    #[serde(skip_serializing)]
    pub password: Option<String>,
    pub desc: Option<String>,
    pub is_del: i64,
    /// 数据库中以 AES-GCM 密文存储；接口出参隐藏
    #[serde(skip_serializing)]
    pub private_key: Option<String>,
    /// 私钥文件路径（明文存储）；SSH 连接时由后端读取文件内容
    pub private_key_path: Option<String>,
    /// 私钥 passphrase（数据库中以 AES-GCM 密文存储）；接口出参隐藏
    #[serde(skip_serializing)]
    pub key_passphrase: Option<String>,
    /// 连接协议：ssh（默认）/ telnet / serial
    pub protocol: String,
    /// 串口波特率（仅 protocol=serial）
    pub baud_rate: Option<i64>,
    /// 串口数据位（仅 protocol=serial）
    pub data_bits: Option<i64>,
    /// 串口停止位（仅 protocol=serial）
    pub stop_bits: Option<i64>,
    /// 串口校验：none/odd/even（仅 protocol=serial）
    pub parity: Option<String>,
    /// 串口流控：none/software/hardware（仅 protocol=serial）
    pub flow_control: Option<String>,
    /// SSH keepalive 间隔（秒）：null 用默认 30s；0 禁用；> 0 自定义
    pub keepalive_interval: Option<i64>,
    /// SSH 不活动超时（秒）：null 用默认 120s；0 禁用；> 0 自定义
    pub inactivity_timeout: Option<i64>,
    /// 终端 idle 时定时发送空字符的间隔（秒），0 或 null 表示不发送
    pub idle_send_interval: Option<i64>,
    /// 跳板机主机 id（仅 SSH；连接时先连该主机再经 direct-tcpip 转发到目标，仅支持一级）
    pub jump_host_id: Option<i64>,
    /// 连接建立后自动执行的命令（终端 ready 后注入；空/None 不执行）
    pub connect_command: Option<String>,
    /// tmux 集成：连接就绪后自动执行 tmux new -A [-s tmux_session]（存在即
    /// attach，不存在则新建）；bastion 会话强制 false（注入会打进菜单 TUI）
    pub tmux_enabled: bool,
    /// tmux 会话名；None/空用 tmux 默认会话
    pub tmux_session: Option<String>,
    /// 堡垒机（交互网关）模式：登录后经菜单选择目标主机；跳过遥测钩子注入
    pub bastion: bool,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct HostCreate {
    pub gid: i64,
    pub name: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub addr: String,
    pub port: String,
    pub username: String,
    pub password: Option<String>,
    pub desc: Option<String>,
    pub private_key: Option<String>,
    pub private_key_path: Option<String>,
    /// 私钥 passphrase（明文入参，落库前加密；空串按未设置处理）
    pub key_passphrase: Option<String>,
    /// 连接协议：ssh（默认）/ telnet / serial
    pub protocol: Option<String>,
    pub baud_rate: Option<i64>,
    pub data_bits: Option<i64>,
    pub stop_bits: Option<i64>,
    pub parity: Option<String>,
    pub flow_control: Option<String>,
    pub keepalive_interval: Option<i64>,
    pub inactivity_timeout: Option<i64>,
    pub idle_send_interval: Option<i64>,
    pub jump_host_id: Option<i64>,
    pub connect_command: Option<String>,
    /// tmux 集成开关（仅 SSH；缺省 false；bastion 时后端强制 false）
    #[serde(default)]
    pub tmux_enabled: bool,
    /// tmux 会话名（空/None 用 tmux 默认会话）
    pub tmux_session: Option<String>,
    /// 堡垒机（交互网关）模式（仅 SSH；缺省 false）
    #[serde(default)]
    pub bastion: bool,
}

#[derive(Debug, Deserialize)]
pub struct HostUpdate {
    pub gid: Option<i64>,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub addr: Option<String>,
    pub port: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub desc: Option<String>,
    pub private_key: Option<String>,
    pub private_key_path: Option<String>,
    /// 私钥 passphrase：Some("") = 清除；Some(s) = 设置；None = 不修改。
    /// 与 password/private_key 同一套「空串即清除」语义
    pub key_passphrase: Option<String>,
    pub protocol: Option<String>,
    pub baud_rate: Option<i64>,
    pub data_bits: Option<i64>,
    pub stop_bits: Option<i64>,
    pub parity: Option<String>,
    pub flow_control: Option<String>,
    pub keepalive_interval: Option<i64>,
    pub inactivity_timeout: Option<i64>,
    pub idle_send_interval: Option<i64>,
    /// 双层 Option：缺省 = 不修改；显式 null = 清除；数值 = 设置。
    /// serde 默认把显式 null 折叠成外层 None（与缺省键不可区分），
    /// 必须用自定义反序列化才能收到 Some(None)
    #[serde(default, deserialize_with = "double_option::deserialize")]
    pub jump_host_id: Option<Option<i64>>,
    /// 双层 Option：缺省 = 不修改（HostTree 拖拽等部分更新不误清）；显式 null = 清除
    #[serde(default, deserialize_with = "double_option::deserialize")]
    pub connect_command: Option<Option<String>>,
    /// tmux 集成开关；None = 不修改
    #[serde(default)]
    pub tmux_enabled: Option<bool>,
    /// 双层 Option：缺省 = 不修改；显式 null = 清除（用 tmux 默认会话）
    #[serde(default, deserialize_with = "double_option::deserialize")]
    pub tmux_session: Option<Option<String>>,
    /// 堡垒机（交互网关）模式开关；None = 不修改
    #[serde(default)]
    pub bastion: Option<bool>,
}

/// 字段存在时（无论 null 还是值）都包成 Some(Option<T>)；
/// 配合 #[serde(default)]，缺省键走 Default 而不经过本函数
pub(crate) mod double_option {
    use serde::{Deserialize, Deserializer};

    pub fn deserialize<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de>,
    {
        Ok(Some(Option::<T>::deserialize(deserializer)?))
    }
}

/// 列表联表 DTO：包含 host 全字段 + 所属 group 名称 / 上级 gid
#[allow(non_snake_case, dead_code)]
#[derive(Debug, Default, sqlx::FromRow, Clone, Serialize, Deserialize)]
pub struct HostWithGroup {
    pub id: i64,
    pub gid: i64,
    pub name: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub addr: String,
    pub port: String,
    pub username: String,
    #[serde(skip_serializing)]
    pub password: Option<String>,
    pub desc: Option<String>,
    pub is_del: i64,
    #[serde(skip_serializing)]
    pub private_key: Option<String>,
    pub private_key_path: Option<String>,
    #[serde(skip_serializing)]
    pub key_passphrase: Option<String>,
    pub protocol: String,
    pub baud_rate: Option<i64>,
    pub data_bits: Option<i64>,
    pub stop_bits: Option<i64>,
    pub parity: Option<String>,
    pub flow_control: Option<String>,
    pub keepalive_interval: Option<i64>,
    pub inactivity_timeout: Option<i64>,
    pub idle_send_interval: Option<i64>,
    pub jump_host_id: Option<i64>,
    pub connect_command: Option<String>,
    /// tmux 集成开关（bastion 会话恒为 false）
    pub tmux_enabled: bool,
    /// tmux 会话名；None/空用 tmux 默认会话
    pub tmux_session: Option<String>,
    /// 堡垒机（交互网关）模式
    pub bastion: bool,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub group_name: Option<String>,
    pub parent_gid: Option<i64>,
}

/// AI 供应商
#[allow(non_snake_case)]
#[derive(Debug, Default, sqlx::FromRow, Clone, Serialize, Deserialize)]
pub struct AiProvider {
    pub id: String,
    pub name: String,
    /// API 类型：openai-completions / anthropic-messages / openai-responses / google-generative-ai
    pub api_type: String,
    pub base_url: String,
    /// API Key（数据库 AES-GCM 加密）
    pub api_key: String,
    /// 候选模型 ID（逗号分隔）
    pub model_ids: String,
    /// 禁用的候选模型 ID（逗号分隔，model_ids 的子集）；空串 = 全部启用
    pub disabled_model_ids: String,
    pub sort_order: i64,
    pub is_del: bool,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

/// Sidecar 引擎配置：每个引擎（claude / pi）一行
#[derive(Debug, Default, sqlx::FromRow, Clone, Serialize, Deserialize)]
pub struct AiEngine {
    pub engine: String,
    pub provider_id: Option<String>,
    pub active_model_id: String,
    /// Thinking Level（仅 pi 引擎使用）
    pub thinking_level: String,
    /// 输入上下文窗口（token 数，空串 = 模型默认）
    pub context_window: String,
    /// 单次输出上限（token 数，空串 = 模型默认）
    pub max_tokens: String,
    /// 上下文保留对话轮数上限（空串 = 不限制，仅 pi 引擎生效）
    pub max_rounds: String,
    /// AI 流式输出开关（'1' = 开启，空串/'0' = 关，两引擎通用）
    pub streaming: String,
    pub updated_at: Option<String>,
}

/// GET /api/ai-engines 的响应：当前激活引擎 + 全部引擎配置
#[derive(Debug, Serialize)]
pub struct AiEnginesState {
    pub active_engine: String,
    pub engines: Vec<AiEngine>,
}

#[derive(Debug, Deserialize)]
pub struct AiProviderCreate {
    pub name: String,
    pub api_type: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub model_ids: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AiProviderUpdate {
    pub name: Option<String>,
    pub api_type: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub model_ids: Option<String>,
    pub disabled_model_ids: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AiEngineUpdate {
    pub provider_id: Option<String>,
    pub active_model_id: Option<String>,
    pub thinking_level: Option<String>,
    pub context_window: Option<String>,
    pub max_tokens: Option<String>,
    pub max_rounds: Option<String>,
    pub streaming: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AiEngineActivate {
    pub engine: String,
}

/// AI 常用语（收藏的用户消息）
#[derive(Debug, Default, sqlx::FromRow, Clone, Serialize, Deserialize)]
pub struct QuickPhrase {
    pub id: i64,
    pub content: String,
    pub sort_order: i64,
    pub created_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct QuickPhraseCreate {
    pub content: String,
}

/// 模板命令（预置命令片段）
#[derive(Debug, Default, sqlx::FromRow, Clone, Serialize, Deserialize)]
pub struct CommandTemplate {
    pub id: i64,
    pub title: String,
    pub command: String,
    pub description: Option<String>,
    pub sort_order: i64,
    pub created_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CommandTemplateCreate {
    pub title: String,
    pub command: String,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CommandTemplateUpdate {
    pub title: Option<String>,
    pub command: Option<String>,
    pub description: Option<String>,
}

/// 已信任的 SSH 主机密钥指纹（TOFU，known_hosts 表）
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct KnownHost {
    pub id: i64,
    pub addr: String,
    pub port: i64,
    pub key_type: String,
    pub fingerprint: String,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

/// Agent 令牌的授权范围（存 agent_tokens.scopes 的 JSON）。
///
/// - `groups`：授权的目录 id，**含整棵子树**
/// - `hosts`：单台主机白名单（`gid = 0` 的根目录主机只能走这里）
/// - `caps`：能力位 —— `exec`（执行命令）、`host_write`（在授权目录内新增 / 修改主机）、
///   `host_delete`（删除 / 恢复授权目录内的主机）、`sftp`（在授权主机上传下载文件）；
///   后三者默认不给
/// - `allow_dangerous`：是否放行危险命令检测命中的命令（默认 false = 拦截）
/// - `allow_terminal`：是否允许复用已激活的终端会话（默认 false = 终端不可见，
///   无人值守场景只走 exec 通道；全局令牌不受此开关约束）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentScopes {
    #[serde(default)]
    pub groups: Vec<i64>,
    #[serde(default)]
    pub hosts: Vec<i64>,
    #[serde(default)]
    pub caps: Vec<String>,
    #[serde(default)]
    pub allow_dangerous: bool,
    #[serde(default)]
    pub allow_terminal: bool,
}

impl AgentScopes {
    pub fn allows_exec(&self) -> bool {
        self.caps.iter().any(|c| c == "exec")
    }

    /// 是否允许新增主机（`host_write` 能力位）
    pub fn allows_host_write(&self) -> bool {
        self.caps.iter().any(|c| c == "host_write")
    }

    /// 是否允许删除 / 恢复主机（`host_delete` 能力位；恢复是删除的逆操作）
    pub fn allows_host_delete(&self) -> bool {
        self.caps.iter().any(|c| c == "host_delete")
    }

    /// 是否允许文件传输（`sftp` 能力位：列目录 / 上传 / 下载授权范围内的主机）
    pub fn allows_sftp(&self) -> bool {
        self.caps.iter().any(|c| c == "sftp")
    }
}

/// Agent 访问令牌（agent_tokens 表）。
///
/// `token_hash` 是 sha256 hex，接口出参隐藏；明文只在创建时返回一次。
/// `scopes` 列是 [`AgentScopes`] 的 JSON 文本，出参时原样透出字符串，
/// 由 service 层解析后用于范围判定。
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct AgentToken {
    pub id: i64,
    pub name: String,
    /// 令牌前缀（仅展示用，便于在列表里认出是哪一枚）
    pub prefix: String,
    #[serde(skip_serializing)]
    pub token_hash: String,
    pub scopes: String,
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

/// 创建 Agent 令牌的入参
#[derive(Debug, Deserialize)]
pub struct AgentTokenCreate {
    pub name: String,
    pub scopes: AgentScopes,
    /// 过期时间（SQLite `datetime('now')` 同格式的 UTC 文本）；缺省 = 永不过期
    pub expires_at: Option<String>,
}

/// 修改 Agent 令牌范围 / 过期时间的入参
#[derive(Debug, Deserialize)]
pub struct AgentTokenUpdate {
    pub name: Option<String>,
    pub scopes: Option<AgentScopes>,
    /// 双层 Option：缺省 = 不修改，显式 null = 改为永不过期
    #[serde(default, deserialize_with = "double_option::deserialize")]
    pub expires_at: Option<Option<String>>,
}

/// Agent 操作审计记录（agent_audit_logs 表）
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct AgentAuditLog {
    pub id: i64,
    pub token_id: Option<i64>,
    pub token_name: Option<String>,
    pub host_id: Option<i64>,
    pub host_name: Option<String>,
    /// 写入时快照的主机地址（addr[:port] 由列表数据决定；旧行为 NULL）
    pub host_addr: Option<String>,
    pub sid: Option<String>,
    pub command: String,
    pub exit_status: Option<i64>,
    /// `ok` / `denied` / `error`
    pub outcome: String,
    pub detail: Option<String>,
    pub created_at: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 前端「清除跳板机」依赖显式 null 被反序列化成 Some(None)，
    /// 缺省键才是 None（不修改）——这是 service::host::update 清除逻辑的前提
    #[test]
    fn host_update_jump_host_id_double_option() {
        let v: HostUpdate = serde_json::from_str(r#"{"jump_host_id":null}"#).unwrap();
        assert_eq!(v.jump_host_id, Some(None));

        let v: HostUpdate = serde_json::from_str(r#"{"jump_host_id":5}"#).unwrap();
        assert_eq!(v.jump_host_id, Some(Some(5)));

        let v: HostUpdate = serde_json::from_str("{}").unwrap();
        assert_eq!(v.jump_host_id, None);
    }

    /// connect_command 同为双层 Option：HostTree 拖拽等部分更新（缺省键）
    /// 不得误清已配置的连接指令；显式 null = 清除
    #[test]
    fn host_update_connect_command_double_option() {
        let v: HostUpdate = serde_json::from_str(r#"{"gid":3}"#).unwrap();
        assert_eq!(v.connect_command, None);

        let v: HostUpdate = serde_json::from_str(r#"{"connect_command":null}"#).unwrap();
        assert_eq!(v.connect_command, Some(None));

        let v: HostUpdate = serde_json::from_str(r#"{"connect_command":"tmux attach"}"#).unwrap();
        assert_eq!(v.connect_command, Some(Some("tmux attach".to_string())));
    }

    /// tmux_session 同为双层 Option：部分更新（缺省键）不得误清会话名；
    /// 显式 null = 清除（回落 tmux 默认会话）；tmux_enabled 缺省 = 不修改
    #[test]
    fn host_update_tmux_fields_partial_semantics() {
        let v: HostUpdate = serde_json::from_str(r#"{"gid":3}"#).unwrap();
        assert_eq!(v.tmux_session, None);
        assert_eq!(v.tmux_enabled, None);

        let v: HostUpdate = serde_json::from_str(r#"{"tmux_session":null}"#).unwrap();
        assert_eq!(v.tmux_session, Some(None));

        let v: HostUpdate = serde_json::from_str(r#"{"tmux_session":"work"}"#).unwrap();
        assert_eq!(v.tmux_session, Some(Some("work".to_string())));

        let v: HostUpdate = serde_json::from_str(r#"{"tmux_enabled":true}"#).unwrap();
        assert_eq!(v.tmux_enabled, Some(true));
    }
}
