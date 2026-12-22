//! Agent 访问令牌：签发、校验、撤销与授权范围判定。
//!
//! 设计要点：
//! - 只存令牌摘要（sha256 hex），明文仅在 `create` 时返回一次，之后无法还原；
//!   比对走 `subtle::ConstantTimeEq`，与全局 token / 操作密码同一口径。
//! - 令牌与 `AppConfig.token` 完全独立：桌面端全局 token 每次启动随机生成，
//!   Agent 令牌必须落库才能跨重启稳定可用。
//! - 授权范围 = 目录子树（`groups.path LIKE '{path}{id}/%'`）+ 单台主机白名单。
//!   `gid = 0`（根 / 无分组）的主机不在任何子树里，只能显式列进 `hosts`。
//!   范围为空 = 不授权任何主机（安全默认）。

use std::collections::HashSet;

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::errors::{AppError, AppResult};
use crate::models::{AgentScopes, AgentToken, AgentTokenCreate, AgentTokenUpdate, DbPool};

/// 令牌明文前缀：便于人工识别与泄露扫描
const TOKEN_PREFIX: &str = "ash_";
/// 展示用前缀长度（`ash_` + 8 位 hex）
const DISPLAY_PREFIX_LEN: usize = TOKEN_PREFIX.len() + 8;
/// 开放的能力位：`exec` 执行命令；`host_write` / `host_delete` 写主机库；`sftp` 文件传输
const ALLOWED_CAPS: [&str; 4] = ["exec", "host_write", "host_delete", "sftp"];

fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn generate_token() -> String {
    use rand::RngExt;
    let mut buf = [0u8; 32];
    rand::rng().fill(&mut buf);
    format!("{TOKEN_PREFIX}{}", hex::encode(buf))
}

/// 解析 scopes 列；非法 JSON 退化为空范围（不授权任何主机），并记一条告警
pub fn parse_scopes(raw: &str) -> AgentScopes {
    match serde_json::from_str::<AgentScopes>(raw) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("agent token scopes parse failed, treating as empty scope: {e}");
            AgentScopes::default()
        }
    }
}

/// 校验范围合法性：能力位必须在白名单内，分组 / 主机 id 必须存在
async fn validate_scopes(pool: &DbPool, scopes: &AgentScopes) -> AppResult<()> {
    for cap in &scopes.caps {
        if !ALLOWED_CAPS.contains(&cap.as_str()) {
            return Err(AppError::BadRequest(format!(
                "unsupported capability: {cap}"
            )));
        }
    }
    for gid in &scopes.groups {
        let exists: Option<i64> =
            sqlx::query_scalar("SELECT id FROM groups WHERE id = ? AND is_del = 0")
                .bind(gid)
                .fetch_optional(pool)
                .await?;
        if exists.is_none() {
            return Err(AppError::BadRequest(format!("group {gid} not found")));
        }
    }
    for hid in &scopes.hosts {
        let exists: Option<i64> =
            sqlx::query_scalar("SELECT id FROM hosts WHERE id = ? AND is_del = 0")
                .bind(hid)
                .fetch_optional(pool)
                .await?;
        if exists.is_none() {
            return Err(AppError::BadRequest(format!("host {hid} not found")));
        }
    }
    Ok(())
}

pub async fn list(pool: &DbPool) -> AppResult<Vec<AgentToken>> {
    let rows = sqlx::query_as::<_, AgentToken>("SELECT * FROM agent_tokens ORDER BY id DESC")
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

pub async fn get(pool: &DbPool, id: i64) -> AppResult<AgentToken> {
    sqlx::query_as::<_, AgentToken>("SELECT * FROM agent_tokens WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("agent token {id}")))
}

/// 签发令牌。返回 `(令牌记录, 明文)`——明文是**唯一一次**可见，务必让调用方
/// 当场展示给用户并提示不可再次查看。
pub async fn create(pool: &DbPool, input: AgentTokenCreate) -> AppResult<(AgentToken, String)> {
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::BadRequest("name 不能为空".into()));
    }
    validate_scopes(pool, &input.scopes).await?;

    let plain = generate_token();
    let hash = hash_token(&plain);
    let prefix: String = plain.chars().take(DISPLAY_PREFIX_LEN).collect();
    let scopes_json = serde_json::to_string(&input.scopes)
        .map_err(|e| AppError::Internal(format!("serialize scopes: {e}")))?;

    let res = sqlx::query(
        "INSERT INTO agent_tokens (name, prefix, token_hash, scopes, expires_at) \
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&name)
    .bind(&prefix)
    .bind(&hash)
    .bind(&scopes_json)
    .bind(&input.expires_at)
    .execute(pool)
    .await?;

    let token = get(pool, res.last_insert_rowid()).await?;
    Ok((token, plain))
}

/// 修改名称 / 范围 / 过期时间（`expires_at` 显式 null = 改为永不过期）
pub async fn update(pool: &DbPool, id: i64, input: AgentTokenUpdate) -> AppResult<AgentToken> {
    let cur = get(pool, id).await?;
    if cur.revoked_at.is_some() {
        return Err(AppError::Conflict("token already revoked".into()));
    }

    let name = match input.name {
        Some(n) => {
            let n = n.trim().to_string();
            if n.is_empty() {
                return Err(AppError::BadRequest("name 不能为空".into()));
            }
            n
        }
        None => cur.name.clone(),
    };

    let scopes_json = match input.scopes {
        Some(s) => {
            validate_scopes(pool, &s).await?;
            serde_json::to_string(&s)
                .map_err(|e| AppError::Internal(format!("serialize scopes: {e}")))?
        }
        None => cur.scopes.clone(),
    };

    let expires_at = match input.expires_at {
        Some(v) => v,
        None => cur.expires_at.clone(),
    };

    sqlx::query(
        "UPDATE agent_tokens SET name = ?, scopes = ?, expires_at = ?, \
         updated_at = datetime('now') WHERE id = ?",
    )
    .bind(&name)
    .bind(&scopes_json)
    .bind(&expires_at)
    .bind(id)
    .execute(pool)
    .await?;

    get(pool, id).await
}

/// 撤销令牌（软状态：保留记录与审计关联，后续请求一律 401）
pub async fn revoke(pool: &DbPool, id: i64) -> AppResult<AgentToken> {
    let cur = get(pool, id).await?;
    if cur.revoked_at.is_none() {
        sqlx::query(
            "UPDATE agent_tokens SET revoked_at = datetime('now'), updated_at = datetime('now') \
             WHERE id = ?",
        )
        .bind(id)
        .execute(pool)
        .await?;
    }
    get(pool, id).await
}

/// 永久删除令牌。**仅允许删除已撤销的**——未撤销的必须先走撤销流程，
/// 不能一步跳过（撤销会断开其会话并明确告知用户后果）。
///
/// 审计表存的是 token_id / token_name 快照，删除令牌行不影响审计追溯。
pub async fn delete(pool: &DbPool, id: i64) -> AppResult<AgentToken> {
    let cur = get(pool, id).await?;
    if cur.revoked_at.is_none() {
        return Err(AppError::Conflict(
            "token must be revoked before it can be deleted".into(),
        ));
    }
    sqlx::query("DELETE FROM agent_tokens WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(cur)
}

/// 校验令牌：不存在 / 已撤销 / 已过期都返回 `None`（调用方一律回 401，
/// 不向外区分原因，避免暴露令牌是否存在）。命中时顺带更新 `last_used_at`。
pub async fn verify(pool: &DbPool, presented: &str) -> AppResult<Option<AgentToken>> {
    let presented = presented.trim();
    if presented.is_empty() {
        return Ok(None);
    }
    let hash = hash_token(presented);

    let row = sqlx::query_as::<_, AgentToken>("SELECT * FROM agent_tokens WHERE token_hash = ?")
        .bind(&hash)
        .fetch_optional(pool)
        .await?;
    let Some(token) = row else {
        return Ok(None);
    };
    // 摘要是无密钥哈希，索引查询本身不构成时序泄露；仍做一次常量时间复核，
    // 与全局 token / 操作密码的校验口径保持一致
    if !bool::from(token.token_hash.as_bytes().ct_eq(hash.as_bytes())) {
        return Ok(None);
    }
    if token.revoked_at.is_some() {
        return Ok(None);
    }
    if let Some(expires_at) = token.expires_at.as_deref() {
        if is_expired(expires_at) {
            return Ok(None);
        }
    }

    sqlx::query("UPDATE agent_tokens SET last_used_at = datetime('now') WHERE id = ?")
        .bind(token.id)
        .execute(pool)
        .await?;

    Ok(Some(token))
}

/// `expires_at` 与 SQLite `datetime('now')` 同格式（UTC，`YYYY-MM-DD HH:MM:SS`）。
/// 解析失败按"未过期"处理——宁可多放行也不要因格式问题把有效令牌全部锁死。
fn is_expired(expires_at: &str) -> bool {
    match chrono::NaiveDateTime::parse_from_str(expires_at.trim(), "%Y-%m-%d %H:%M:%S") {
        Ok(t) => t <= chrono::Utc::now().naive_utc(),
        Err(e) => {
            log::warn!("agent token expires_at parse failed ({expires_at:?}): {e}");
            false
        }
    }
}

/// 展开授权目录的子树 id 集合（含目录自身）。已删除的目录不贡献任何授权。
async fn expand_groups(pool: &DbPool, ids: &[i64]) -> AppResult<HashSet<i64>> {
    let mut out = HashSet::new();
    for id in ids {
        let path: Option<String> =
            sqlx::query_scalar("SELECT path FROM groups WHERE id = ? AND is_del = 0")
                .bind(id)
                .fetch_optional(pool)
                .await?;
        let Some(path) = path else { continue };

        out.insert(*id);
        // 子树前缀 = 自身 path + 自身 id + "/"，与 group.rs 的路径枚举约定一致
        let like_pat = format!("{}{}/%", path, id);
        let descendants: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM groups WHERE path LIKE ? AND is_del = 0")
                .bind(&like_pat)
                .fetch_all(pool)
                .await?;
        out.extend(descendants);
    }
    Ok(out)
}

/// 令牌授权的目录 id 集合（授权目录自身 + 整棵子树，已删除目录不贡献授权）。
///
/// 列目录时一次拿到全集，避免对每个目录各跑一遍 [`group_in_scope`]。
pub async fn authorized_group_ids(pool: &DbPool, scopes: &AgentScopes) -> AppResult<HashSet<i64>> {
    if scopes.groups.is_empty() {
        return Ok(HashSet::new());
    }
    expand_groups(pool, &scopes.groups).await
}

/// 主机是否落在令牌授权范围内。
///
/// 调用方必须对**跳板机**（`host.jump_host_id`）同样调用一次，否则可用范围外
/// 的跳板机凭证会被间接使用。
pub async fn host_in_scope(
    pool: &DbPool,
    scopes: &AgentScopes,
    host_id: i64,
    gid: i64,
) -> AppResult<bool> {
    if scopes.hosts.contains(&host_id) {
        return Ok(true);
    }
    if gid == 0 || scopes.groups.is_empty() {
        return Ok(false);
    }
    let allowed = expand_groups(pool, &scopes.groups).await?;
    Ok(allowed.contains(&gid))
}

/// 目录是否落在令牌授权范围内（新增主机用：主机还不存在，只能按目录判）。
///
/// 与 [`host_in_scope`] 的差异：不看单台主机白名单（那是对已存在主机的授权），
/// 且 `gid = 0`（根目录）恒不在任何子树里 —— 写主机库必须落在授权目录内。
pub async fn group_in_scope(pool: &DbPool, scopes: &AgentScopes, gid: i64) -> AppResult<bool> {
    if gid == 0 || scopes.groups.is_empty() {
        return Ok(false);
    }
    let allowed = expand_groups(pool, &scopes.groups).await?;
    Ok(allowed.contains(&gid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_hash_is_stable_and_differs_per_token() {
        let a = hash_token("ash_aaa");
        let b = hash_token("ash_aaa");
        let c = hash_token("ash_bbb");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn generated_token_has_prefix_and_entropy() {
        let t = generate_token();
        assert!(t.starts_with(TOKEN_PREFIX));
        // 32 字节 hex
        assert_eq!(t.len(), TOKEN_PREFIX.len() + 64);
        assert_ne!(t, generate_token());
    }

    #[test]
    fn expiry_compares_against_utc_now() {
        assert!(is_expired("2000-01-01 00:00:00"));
        assert!(!is_expired("2999-01-01 00:00:00"));
        // 解析失败按未过期处理
        assert!(!is_expired("not-a-date"));
    }

    #[test]
    fn scopes_default_denies_everything() {
        let s = parse_scopes("{}");
        assert!(s.groups.is_empty() && s.hosts.is_empty());
        assert!(!s.allows_exec());
        // 写主机库与文件传输的能力位默认都不给
        assert!(!s.allows_host_write());
        assert!(!s.allows_host_delete());
        assert!(!s.allows_sftp());
        assert!(!s.allow_dangerous);
        assert!(!s.allow_terminal);

        let s = parse_scopes("not json");
        assert!(s.groups.is_empty() && s.hosts.is_empty());
    }

    #[test]
    fn scopes_parse_host_write_caps() {
        let s = parse_scopes(r#"{"groups":[1],"caps":["exec","host_write","host_delete","sftp"]}"#);
        assert!(s.allows_exec());
        assert!(s.allows_host_write());
        assert!(s.allows_host_delete());
        assert!(s.allows_sftp());

        // 只有 exec 的旧令牌不会因为新增能力位而被动获得写权限
        let s = parse_scopes(r#"{"groups":[1],"caps":["exec"]}"#);
        assert!(!s.allows_host_write());
        assert!(!s.allows_host_delete());
        assert!(!s.allows_sftp());
    }

    /// 能力位白名单：四个开放能力位可签发，未知能力位一律 400
    #[tokio::test]
    async fn validate_scopes_accepts_host_caps_only() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::models::init_pool(&dir.path().join("tokens.db"))
            .await
            .unwrap();

        let ok = AgentScopes {
            caps: vec![
                "exec".into(),
                "host_write".into(),
                "host_delete".into(),
                "sftp".into(),
            ],
            ..Default::default()
        };
        assert!(validate_scopes(&pool, &ok).await.is_ok());

        let bad = AgentScopes {
            caps: vec!["host_root".into()],
            ..Default::default()
        };
        assert!(matches!(
            validate_scopes(&pool, &bad).await.unwrap_err(),
            AppError::BadRequest(_)
        ));

        pool.close().await;
    }

    /// 新增主机的目录范围：授权目录自身 + 子树命中；根目录、范围外目录、
    /// 已删除目录都不命中；单台主机白名单不参与（主机还不存在）
    #[tokio::test]
    async fn group_in_scope_covers_subtree_only() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::models::init_pool(&dir.path().join("tokens.db"))
            .await
            .unwrap();

        // 目录路径约定：根目录 path = '/'，子目录 path = 父 path + 父 id + '/'
        let prod = sqlx::query("INSERT INTO groups (name, path) VALUES ('prod', '/')")
            .execute(&pool)
            .await
            .unwrap()
            .last_insert_rowid();
        let web = sqlx::query("INSERT INTO groups (parent_id, name, path) VALUES (?, 'web', ?)")
            .bind(prod)
            .bind(format!("/{prod}/"))
            .execute(&pool)
            .await
            .unwrap()
            .last_insert_rowid();
        let dev = sqlx::query("INSERT INTO groups (name, path) VALUES ('dev', '/')")
            .execute(&pool)
            .await
            .unwrap()
            .last_insert_rowid();

        let scopes = AgentScopes {
            groups: vec![prod],
            hosts: vec![dev],
            caps: vec!["host_write".into()],
            ..Default::default()
        };
        assert!(group_in_scope(&pool, &scopes, prod).await.unwrap());
        assert!(group_in_scope(&pool, &scopes, web).await.unwrap());
        assert!(!group_in_scope(&pool, &scopes, dev).await.unwrap());
        assert!(!group_in_scope(&pool, &scopes, 0).await.unwrap());

        // 列目录用的一次性全集：授权目录自身 + 子树，不含范围外目录
        let ids = authorized_group_ids(&pool, &scopes).await.unwrap();
        assert!(ids.contains(&prod) && ids.contains(&web));
        assert!(!ids.contains(&dev));

        // 授权目录被删后不再贡献授权
        sqlx::query("UPDATE groups SET is_del = 1 WHERE id = ?")
            .bind(prod)
            .execute(&pool)
            .await
            .unwrap();
        assert!(!group_in_scope(&pool, &scopes, prod).await.unwrap());
        assert!(!group_in_scope(&pool, &scopes, web).await.unwrap());
        assert!(authorized_group_ids(&pool, &scopes)
            .await
            .unwrap()
            .is_empty());

        // 没授权任何目录时是空集（安全默认）
        let none = AgentScopes::default();
        assert!(authorized_group_ids(&pool, &none).await.unwrap().is_empty());

        pool.close().await;
    }

    #[test]
    fn scopes_parse_full_payload() {
        let s = parse_scopes(
            r#"{"groups":[1,2],"hosts":[7],"caps":["exec"],"allow_dangerous":true,"allow_terminal":true}"#,
        );
        assert_eq!(s.groups, vec![1, 2]);
        assert_eq!(s.hosts, vec![7]);
        assert!(s.allows_exec());
        assert!(s.allow_dangerous);
        assert!(s.allow_terminal);

        // 旧令牌的 scopes 缺 allow_terminal 字段 → 反序列化为 false（纪律默认关）
        let s =
            parse_scopes(r#"{"groups":[1],"hosts":[],"caps":["exec"],"allow_dangerous":false}"#);
        assert!(!s.allow_terminal);
    }

    /// 删除门禁：未撤销的令牌拒绝删除；撤销后可删，行消失且令牌校验随之失效
    #[tokio::test]
    async fn delete_requires_revoked_and_removes_row() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::models::init_pool(&dir.path().join("tokens.db"))
            .await
            .unwrap();

        let (token, plain) = create(
            &pool,
            AgentTokenCreate {
                name: "t".into(),
                scopes: AgentScopes {
                    caps: vec!["exec".into()],
                    ..Default::default()
                },
                expires_at: None,
            },
        )
        .await
        .unwrap();
        assert!(!plain.is_empty());

        // 未撤销：删除被拒（409），令牌仍可校验
        let err = delete(&pool, token.id).await.unwrap_err();
        assert!(matches!(err, AppError::Conflict(_)));
        assert!(verify(&pool, &plain).await.unwrap().is_some());

        // 撤销后：删除成功，行消失，校验随之失效
        revoke(&pool, token.id).await.unwrap();
        let removed = delete(&pool, token.id).await.unwrap();
        assert!(removed.revoked_at.is_some());
        assert!(get(&pool, token.id).await.is_err());
        assert!(verify(&pool, &plain).await.unwrap().is_none());

        pool.close().await;
    }
}
