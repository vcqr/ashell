use std::str::FromStr;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;

use crate::errors::AppResult;

pub type DbPool = SqlitePool;

/// 初始化连接池并执行 migration
pub async fn init_pool(db_path: &std::path::Path) -> AppResult<DbPool> {
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let url = format!("sqlite://{}", db_path.to_string_lossy().replace('\\', "/"));
    let opts = SqliteConnectOptions::from_str(&url)?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal);

    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(opts)
        .await?;

    migrate(&pool).await?;
    Ok(pool)
}

async fn migrate(pool: &DbPool) -> AppResult<()> {
    // 版本追踪表：记录已执行的迁移版本号
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS schema_version (
            version     INTEGER PRIMARY KEY,
            applied_at  TEXT DEFAULT (datetime('now'))
        );
        "#,
    )
    .execute(pool)
    .await?;

    let current: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(version), 0) FROM schema_version")
        .fetch_one(pool)
        .await?;

    // v1: 基础表结构
    if current < 1 {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS groups (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                parent_id   INTEGER NOT NULL DEFAULT 0,
                name        TEXT NOT NULL,
                path        TEXT NOT NULL DEFAULT '/',
                level       INTEGER NOT NULL DEFAULT 0,
                is_del      INTEGER NOT NULL DEFAULT 0,
                created_at  TEXT DEFAULT (datetime('now')),
                updated_at  TEXT DEFAULT (datetime('now'))
            );
            "#,
        )
        .execute(pool)
        .await?;

        sqlx::query("CREATE INDEX IF NOT EXISTS idx_groups_parent ON groups(parent_id);")
            .execute(pool)
            .await?;
        sqlx::query("CREATE INDEX IF NOT EXISTS idx_groups_path ON groups(path);")
            .execute(pool)
            .await?;

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS hosts (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                gid         INTEGER NOT NULL DEFAULT 0,
                name        TEXT NOT NULL,
                icon        TEXT,
                color       TEXT,
                addr        TEXT NOT NULL,
                port        TEXT NOT NULL DEFAULT '22',
                username    TEXT NOT NULL,
                password    TEXT,
                desc        TEXT,
                is_del      INTEGER NOT NULL DEFAULT 0,
                private_key TEXT,
                created_at  TEXT DEFAULT (datetime('now')),
                updated_at  TEXT DEFAULT (datetime('now'))
            );
            "#,
        )
        .execute(pool)
        .await?;

        sqlx::query("CREATE INDEX IF NOT EXISTS idx_hosts_gid ON hosts(gid);")
            .execute(pool)
            .await?;

        sqlx::query("INSERT INTO schema_version (version) VALUES (1)")
            .execute(pool)
            .await?;
    }

    // v2: hosts 增加 private_key_path 字段
    if current < 2 {
        sqlx::query("ALTER TABLE hosts ADD COLUMN private_key_path TEXT")
            .execute(pool)
            .await
            .ok();

        sqlx::query("INSERT INTO schema_version (version) VALUES (2)")
            .execute(pool)
            .await?;
    }

    // v3: hosts 增加 protocol + 串口配置字段
    if current < 3 {
        sqlx::query("ALTER TABLE hosts ADD COLUMN protocol TEXT NOT NULL DEFAULT 'ssh'")
            .execute(pool)
            .await
            .ok();
        sqlx::query("ALTER TABLE hosts ADD COLUMN baud_rate INTEGER")
            .execute(pool)
            .await
            .ok();
        sqlx::query("ALTER TABLE hosts ADD COLUMN data_bits INTEGER")
            .execute(pool)
            .await
            .ok();
        sqlx::query("ALTER TABLE hosts ADD COLUMN stop_bits INTEGER")
            .execute(pool)
            .await
            .ok();
        sqlx::query("ALTER TABLE hosts ADD COLUMN parity TEXT")
            .execute(pool)
            .await
            .ok();
        sqlx::query("ALTER TABLE hosts ADD COLUMN flow_control TEXT")
            .execute(pool)
            .await
            .ok();

        sqlx::query("INSERT INTO schema_version (version) VALUES (3)")
            .execute(pool)
            .await?;
    }

    // v4: hosts 增加 SSH 保活/超时/idle 配置字段
    if current < 4 {
        sqlx::query("ALTER TABLE hosts ADD COLUMN keepalive_interval INTEGER")
            .execute(pool)
            .await
            .ok();
        sqlx::query("ALTER TABLE hosts ADD COLUMN inactivity_timeout INTEGER")
            .execute(pool)
            .await
            .ok();
        sqlx::query("ALTER TABLE hosts ADD COLUMN idle_send_interval INTEGER")
            .execute(pool)
            .await
            .ok();

        sqlx::query("INSERT INTO schema_version (version) VALUES (4)")
            .execute(pool)
            .await?;
    }

    // v5: AI 供应商表
    if current < 5 {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS ai_providers (
                id          TEXT PRIMARY KEY,
                name        TEXT NOT NULL,
                sidecar_type TEXT NOT NULL DEFAULT 'claude',
                sort_order  INTEGER NOT NULL DEFAULT 0,
                is_active   INTEGER NOT NULL DEFAULT 0,
                url         TEXT NOT NULL DEFAULT '',
                api_key     TEXT NOT NULL DEFAULT '',
                model_ids   TEXT NOT NULL DEFAULT '',
                active_model_id TEXT NOT NULL DEFAULT '',
                pi_provider    TEXT NOT NULL DEFAULT '',
                pi_model       TEXT NOT NULL DEFAULT '',
                pi_model_ids   TEXT NOT NULL DEFAULT '',
                pi_base_url    TEXT NOT NULL DEFAULT '',
                pi_api_key     TEXT NOT NULL DEFAULT '',
                pi_api         TEXT NOT NULL DEFAULT '',
                pi_thinking_level TEXT NOT NULL DEFAULT '',
                is_del      INTEGER NOT NULL DEFAULT 0,
                created_at  TEXT DEFAULT (datetime('now')),
                updated_at  TEXT DEFAULT (datetime('now'))
            );
            "#,
        )
        .execute(pool)
        .await?;

        sqlx::query("INSERT INTO schema_version (version) VALUES (5)")
            .execute(pool)
            .await?;
    }

    // v6: AI 供应商与 sidecar 引擎解耦
    // 供应商表重建为纯端点定义（丢弃旧的 sidecar 混合字段），
    // 引擎配置（关联供应商/激活模型/thinking level）独立成表。
    // 旧数据由 service 层在表为空时从 .env 重新迁移。
    if current < 6 {
        sqlx::query("DROP TABLE IF EXISTS ai_providers")
            .execute(pool)
            .await?;

        sqlx::query(
            r#"
            CREATE TABLE ai_providers (
                id          TEXT PRIMARY KEY,
                name        TEXT NOT NULL,
                api_type    TEXT NOT NULL DEFAULT 'openai-completions',
                base_url    TEXT NOT NULL DEFAULT '',
                api_key     TEXT NOT NULL DEFAULT '',
                model_ids   TEXT NOT NULL DEFAULT '',
                sort_order  INTEGER NOT NULL DEFAULT 0,
                is_del      INTEGER NOT NULL DEFAULT 0,
                created_at  TEXT DEFAULT (datetime('now')),
                updated_at  TEXT DEFAULT (datetime('now'))
            );
            "#,
        )
        .execute(pool)
        .await?;

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS ai_engines (
                engine          TEXT PRIMARY KEY,
                provider_id     TEXT,
                active_model_id TEXT NOT NULL DEFAULT '',
                thinking_level  TEXT NOT NULL DEFAULT 'off',
                updated_at      TEXT DEFAULT (datetime('now'))
            );
            "#,
        )
        .execute(pool)
        .await?;

        // KV 设置表（当前激活引擎等）
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS app_settings (
                key   TEXT PRIMARY KEY,
                value TEXT
            );
            "#,
        )
        .execute(pool)
        .await?;

        sqlx::query("INSERT INTO schema_version (version) VALUES (6)")
            .execute(pool)
            .await?;
    }

    // v7: AI 常用语（快捷收藏的用户消息）
    if current < 7 {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS quick_phrases (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                content     TEXT NOT NULL,
                sort_order  INTEGER NOT NULL DEFAULT 0,
                created_at  TEXT DEFAULT (datetime('now'))
            );
            "#,
        )
        .execute(pool)
        .await?;

        sqlx::query("INSERT INTO schema_version (version) VALUES (7)")
            .execute(pool)
            .await?;
    }

    // v8: 模板命令（预置命令片段）
    if current < 8 {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS command_templates (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                title       TEXT NOT NULL,
                command     TEXT NOT NULL,
                description TEXT,
                sort_order  INTEGER NOT NULL DEFAULT 0,
                created_at  TEXT DEFAULT (datetime('now'))
            );
            "#,
        )
        .execute(pool)
        .await?;

        sqlx::query("INSERT INTO schema_version (version) VALUES (8)")
            .execute(pool)
            .await?;
    }

    // v9: hosts 增加跳板机引用（指向另一台 SSH 主机的 id，仅支持一级）
    if current < 9 {
        sqlx::query("ALTER TABLE hosts ADD COLUMN jump_host_id INTEGER")
            .execute(pool)
            .await
            .ok();

        sqlx::query("INSERT INTO schema_version (version) VALUES (9)")
            .execute(pool)
            .await?;
    }

    // v10: hosts 增加连接后自动执行的命令（SSH 终端 ready 后由前端注入执行）
    if current < 10 {
        sqlx::query("ALTER TABLE hosts ADD COLUMN connect_command TEXT")
            .execute(pool)
            .await
            .ok();

        sqlx::query("INSERT INTO schema_version (version) VALUES (10)")
            .execute(pool)
            .await?;
    }

    // v11: known_hosts 表（SSH 主机密钥指纹 TOFU 校验，按 addr+port+key_type 唯一）
    if current < 11 {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS known_hosts (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                addr        TEXT NOT NULL,
                port        INTEGER NOT NULL,
                key_type    TEXT NOT NULL,
                fingerprint TEXT NOT NULL,
                created_at  TEXT DEFAULT (datetime('now')),
                updated_at  TEXT DEFAULT (datetime('now')),
                UNIQUE(addr, port, key_type)
            );
            "#,
        )
        .execute(pool)
        .await?;

        sqlx::query("INSERT INTO schema_version (version) VALUES (11)")
            .execute(pool)
            .await?;
    }

    // v12: hosts 增加密钥 passphrase 字段（AES-GCM 加密落盘，供解码带口令的私钥）
    if current < 12 {
        sqlx::query("ALTER TABLE hosts ADD COLUMN key_passphrase TEXT")
            .execute(pool)
            .await
            .ok();

        sqlx::query("INSERT INTO schema_version (version) VALUES (12)")
            .execute(pool)
            .await?;
    }

    // v13: ai_engines 增加上下文控制字段（空串 = 默认/不限制；物化到 .env 供 pi sidecar 读取）
    if current < 13 {
        // sqlx 0.9 的 query() 只接受 &'static str，不能循环拼 SQL
        sqlx::query("ALTER TABLE ai_engines ADD COLUMN context_window TEXT NOT NULL DEFAULT ''")
            .execute(pool)
            .await
            .ok();
        sqlx::query("ALTER TABLE ai_engines ADD COLUMN max_tokens TEXT NOT NULL DEFAULT ''")
            .execute(pool)
            .await
            .ok();
        sqlx::query("ALTER TABLE ai_engines ADD COLUMN max_rounds TEXT NOT NULL DEFAULT ''")
            .execute(pool)
            .await
            .ok();

        sqlx::query("INSERT INTO schema_version (version) VALUES (13)")
            .execute(pool)
            .await?;
    }

    // v14: hosts 增加堡垒机（交互网关）标记。标记后连接跳过 shell 探测与
    // 遥测注入（注入行会打进堡垒机菜单 TUI）；SFTP 面板保持可用——
    // GateShell 类网关的 sftp 根目录即主机列表，进入主机目录可浏览该机文件
    if current < 14 {
        sqlx::query("ALTER TABLE hosts ADD COLUMN bastion INTEGER NOT NULL DEFAULT 0")
            .execute(pool)
            .await
            .ok();

        sqlx::query("INSERT INTO schema_version (version) VALUES (14)")
            .execute(pool)
            .await?;
    }

    // v15: ai_providers 增加候选模型禁用列表（逗号分隔子集）。model_ids 保持
    // 全量，启用 = 全量 − 禁用；旧数据该列为空串，行为不变
    if current < 15 {
        sqlx::query(
            "ALTER TABLE ai_providers ADD COLUMN disabled_model_ids TEXT NOT NULL DEFAULT ''",
        )
        .execute(pool)
        .await
        .ok();

        sqlx::query("INSERT INTO schema_version (version) VALUES (15)")
            .execute(pool)
            .await?;
    }

    // v16: ai_engines 增加 streaming 开关（'0' = 显式关闭 AI 流式输出，空/'1' =
    // 开启；后续默认语义翻转为「未配置即开启」，物化到 .env 的 AI_STREAMING 供
    // sidecar 读取）
    if current < 16 {
        sqlx::query("ALTER TABLE ai_engines ADD COLUMN streaming TEXT NOT NULL DEFAULT ''")
            .execute(pool)
            .await
            .ok();

        sqlx::query("INSERT INTO schema_version (version) VALUES (16)")
            .execute(pool)
            .await?;
    }

    // v17: hosts 增加 tmux 集成字段（tmux_enabled = 连接就绪后自动执行
    // tmux new -A [-s 会话名]；tmux_session 为空用 tmux 默认会话。
    // bastion 会话落库时强制 tmux_enabled = 0）
    if current < 17 {
        sqlx::query("ALTER TABLE hosts ADD COLUMN tmux_enabled INTEGER NOT NULL DEFAULT 0")
            .execute(pool)
            .await
            .ok();

        sqlx::query("ALTER TABLE hosts ADD COLUMN tmux_session TEXT")
            .execute(pool)
            .await
            .ok();

        sqlx::query("INSERT INTO schema_version (version) VALUES (17)")
            .execute(pool)
            .await?;
    }

    // v18: Agent 访问令牌与审计日志。
    // agent_tokens 只存令牌摘要（sha256 hex），明文仅创建时返回一次；
    // scopes 为 JSON：{"groups":[id..],"hosts":[id..],"caps":["exec"],"allow_dangerous":false}。
    // 两张表都不纳入备份（凭据与本机审计记录，跨设备恢复无意义）。
    if current < 18 {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS agent_tokens (
                id           INTEGER PRIMARY KEY AUTOINCREMENT,
                name         TEXT NOT NULL,
                prefix       TEXT NOT NULL,
                token_hash   TEXT NOT NULL UNIQUE,
                scopes       TEXT NOT NULL,
                expires_at   TEXT,
                last_used_at TEXT,
                revoked_at   TEXT,
                created_at   TEXT DEFAULT (datetime('now')),
                updated_at   TEXT DEFAULT (datetime('now'))
            );
            "#,
        )
        .execute(pool)
        .await?;

        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_agent_tokens_hash ON agent_tokens(token_hash);",
        )
        .execute(pool)
        .await?;

        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS agent_audit_logs (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                token_id    INTEGER,
                token_name  TEXT,
                host_id     INTEGER,
                host_name   TEXT,
                sid         TEXT,
                command     TEXT NOT NULL,
                exit_status INTEGER,
                outcome     TEXT NOT NULL,
                detail      TEXT,
                created_at  TEXT DEFAULT (datetime('now'))
            );
            "#,
        )
        .execute(pool)
        .await?;

        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_agent_audit_created ON agent_audit_logs(created_at);",
        )
        .execute(pool)
        .await?;

        sqlx::query("INSERT INTO schema_version (version) VALUES (18)")
            .execute(pool)
            .await?;
    }

    // v19: agent_audit_logs 增加主机地址快照列。审计是证据记录，主机之后可能被
    // 改名 / 删除，地址必须在写入时定格（旧行该列为 NULL，保持原样不回填）
    if current < 19 {
        sqlx::query("ALTER TABLE agent_audit_logs ADD COLUMN host_addr TEXT")
            .execute(pool)
            .await?;

        sqlx::query("INSERT INTO schema_version (version) VALUES (19)")
            .execute(pool)
            .await?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Row;

    const LATEST_VERSION: i64 = 19;

    async fn current_version(pool: &DbPool) -> i64 {
        sqlx::query_scalar("SELECT COALESCE(MAX(version), 0) FROM schema_version")
            .fetch_one(pool)
            .await
            .unwrap()
    }

    async fn table_names(pool: &DbPool) -> Vec<String> {
        let rows = sqlx::query("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
            .fetch_all(pool)
            .await
            .unwrap();
        rows.iter().map(|r| r.get::<String, _>("name")).collect()
    }

    #[tokio::test]
    async fn fresh_db_migrates_to_latest() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("fresh.db");
        let pool = init_pool(&db_path).await.unwrap();

        assert_eq!(current_version(&pool).await, LATEST_VERSION);

        let tables = table_names(&pool).await;
        for expected in [
            "groups",
            "hosts",
            "ai_providers",
            "ai_engines",
            "app_settings",
            "quick_phrases",
            "command_templates",
            "agent_tokens",
            "agent_audit_logs",
            "schema_version",
        ] {
            assert!(
                tables.contains(&expected.to_string()),
                "missing table {expected}"
            );
        }

        pool.close().await;
    }

    #[tokio::test]
    async fn migration_is_idempotent_and_keeps_data() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("idempotent.db");
        let pool = init_pool(&db_path).await.unwrap();

        sqlx::query("INSERT INTO groups (parent_id, name, path, level) VALUES (0, 'prod', '/', 0)")
            .execute(&pool)
            .await
            .unwrap();

        // 释放连接后对同一文件再次 init：迁移不应重复执行，数据必须保留
        pool.close().await;
        let pool2 = init_pool(&db_path).await.unwrap();

        assert_eq!(current_version(&pool2).await, LATEST_VERSION);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM groups WHERE name = 'prod'")
            .fetch_one(&pool2)
            .await
            .unwrap();
        assert_eq!(count, 1);

        pool2.close().await;
    }

    /// 模拟 v1 旧库（0.1.x 早期版本只建了 groups/hosts）升级到最新：
    /// 既有主机数据不能丢，v2+ 新增列必须可用。
    #[tokio::test]
    async fn upgrade_from_v1_preserves_data_and_adds_columns() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("legacy_v1.db");

        {
            let opts = SqliteConnectOptions::from_str(&format!(
                "sqlite://{}",
                db_path.to_string_lossy().replace('\\', "/")
            ))
            .unwrap()
            .create_if_missing(true);
            let legacy = SqlitePoolOptions::new()
                .max_connections(1)
                .connect_with(opts)
                .await
                .unwrap();

            // v1 的表结构（与 migrate 中 current < 1 分支一致）
            sqlx::query(
                r#"
                CREATE TABLE groups (
                    id          INTEGER PRIMARY KEY AUTOINCREMENT,
                    parent_id   INTEGER NOT NULL DEFAULT 0,
                    name        TEXT NOT NULL,
                    path        TEXT NOT NULL DEFAULT '/',
                    level       INTEGER NOT NULL DEFAULT 0,
                    is_del      INTEGER NOT NULL DEFAULT 0,
                    created_at  TEXT DEFAULT (datetime('now')),
                    updated_at  TEXT DEFAULT (datetime('now'))
                );
                CREATE TABLE hosts (
                    id          INTEGER PRIMARY KEY AUTOINCREMENT,
                    gid         INTEGER NOT NULL DEFAULT 0,
                    name        TEXT NOT NULL,
                    icon        TEXT,
                    color       TEXT,
                    addr        TEXT NOT NULL,
                    port        TEXT NOT NULL DEFAULT '22',
                    username    TEXT NOT NULL,
                    password    TEXT,
                    desc        TEXT,
                    is_del      INTEGER NOT NULL DEFAULT 0,
                    private_key TEXT,
                    created_at  TEXT DEFAULT (datetime('now')),
                    updated_at  TEXT DEFAULT (datetime('now'))
                );
                CREATE TABLE schema_version (
                    version     INTEGER PRIMARY KEY,
                    applied_at  TEXT DEFAULT (datetime('now'))
                );
                INSERT INTO schema_version (version) VALUES (1);
                "#,
            )
            .execute(&legacy)
            .await
            .unwrap();

            sqlx::query(
                "INSERT INTO hosts (gid, name, addr, port, username, password) \
                 VALUES (0, 'legacy-host', '192.168.1.10', '22', 'admin', 'old-cipher')",
            )
            .execute(&legacy)
            .await
            .unwrap();

            legacy.close().await;
        }

        // 跑完整迁移
        let pool = init_pool(&db_path).await.unwrap();

        assert_eq!(current_version(&pool).await, LATEST_VERSION);

        // 旧数据完整保留
        let row = sqlx::query("SELECT name, addr, username, password FROM hosts WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(row.get::<String, _>("name"), "legacy-host");
        assert_eq!(row.get::<String, _>("addr"), "192.168.1.10");
        assert_eq!(row.get::<String, _>("username"), "admin");
        assert_eq!(row.get::<String, _>("password"), "old-cipher");

        // v2+ 新增列可写（v2 private_key_path、v3 protocol、v9 jump_host_id、v12 key_passphrase）
        sqlx::query(
            "UPDATE hosts SET private_key_path = '/tmp/id_ed25519', protocol = 'ssh', \
             jump_host_id = 3, key_passphrase = 'enc-passphrase' WHERE id = 1",
        )
        .execute(&pool)
        .await
        .unwrap();

        let proto: String = sqlx::query_scalar("SELECT protocol FROM hosts WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(proto, "ssh");

        let pp: String = sqlx::query_scalar("SELECT key_passphrase FROM hosts WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(pp, "enc-passphrase");

        pool.close().await;
    }

    /// 模拟 v14 旧库升级到 v15：ai_providers 既有行保留，
    /// 新增 disabled_model_ids 列默认空串（全部启用，行为不变）。
    #[tokio::test]
    async fn upgrade_from_v14_adds_disabled_model_ids_column() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("legacy_v14.db");

        {
            let opts = SqliteConnectOptions::from_str(&format!(
                "sqlite://{}",
                db_path.to_string_lossy().replace('\\', "/")
            ))
            .unwrap()
            .create_if_missing(true);
            let legacy = SqlitePoolOptions::new()
                .max_connections(1)
                .connect_with(opts)
                .await
                .unwrap();

            // v14 的 ai_providers 表结构（与 migrate 中 current < 6 分支一致）
            sqlx::query(
                r#"
                CREATE TABLE ai_providers (
                    id          TEXT PRIMARY KEY,
                    name        TEXT NOT NULL,
                    api_type    TEXT NOT NULL DEFAULT 'openai-completions',
                    base_url    TEXT NOT NULL DEFAULT '',
                    api_key     TEXT NOT NULL DEFAULT '',
                    model_ids   TEXT NOT NULL DEFAULT '',
                    sort_order  INTEGER NOT NULL DEFAULT 0,
                    is_del      INTEGER NOT NULL DEFAULT 0,
                    created_at  TEXT DEFAULT (datetime('now')),
                    updated_at  TEXT DEFAULT (datetime('now'))
                );
                CREATE TABLE schema_version (
                    version     INTEGER PRIMARY KEY,
                    applied_at  TEXT DEFAULT (datetime('now'))
                );
                INSERT INTO schema_version (version) VALUES (14);
                "#,
            )
            .execute(&legacy)
            .await
            .unwrap();

            sqlx::query(
                "INSERT INTO ai_providers (id, name, model_ids) \
                 VALUES ('p1', 'legacy-provider', 'm-a, m-b')",
            )
            .execute(&legacy)
            .await
            .unwrap();

            legacy.close().await;
        }

        let pool = init_pool(&db_path).await.unwrap();

        assert_eq!(current_version(&pool).await, LATEST_VERSION);

        // 既有行保留，新列默认空串
        let row = sqlx::query(
            "SELECT name, model_ids, disabled_model_ids FROM ai_providers WHERE id = 'p1'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(row.get::<String, _>("name"), "legacy-provider");
        assert_eq!(row.get::<String, _>("model_ids"), "m-a, m-b");
        assert_eq!(row.get::<String, _>("disabled_model_ids"), "");

        // 新列可写
        sqlx::query("UPDATE ai_providers SET disabled_model_ids = 'm-b' WHERE id = 'p1'")
            .execute(&pool)
            .await
            .unwrap();
        let disabled: String =
            sqlx::query_scalar("SELECT disabled_model_ids FROM ai_providers WHERE id = 'p1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(disabled, "m-b");

        pool.close().await;
    }
}
