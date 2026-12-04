use subtle::ConstantTimeEq;

use crate::config::crypto;
use crate::errors::{AppError, AppResult};
use crate::models::DbPool;

const SETTING_OP_PASSWORD: &str = "op_password";

/// 操作密码是否已设置
pub async fn is_set(pool: &DbPool) -> AppResult<bool> {
    let v: Option<String> = sqlx::query_scalar("SELECT value FROM app_settings WHERE key = ?")
        .bind(SETTING_OP_PASSWORD)
        .fetch_optional(pool)
        .await?;
    Ok(v.is_some())
}

/// 写入（插入或覆盖）操作密码密文。不做"是否已设置"校验，仅供内部调用：
/// `set` 在校验后调用，`change` 在验证旧密码后调用。
async fn upsert(pool: &DbPool, key: &[u8; 32], password: &str) -> AppResult<()> {
    if password.is_empty() {
        return Err(AppError::BadRequest(
            "operation password cannot be empty".into(),
        ));
    }
    let encrypted = crypto::encrypt(key, password)?;
    sqlx::query(
        "INSERT INTO app_settings (key, value) VALUES (?, ?) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(SETTING_OP_PASSWORD)
    .bind(encrypted)
    .execute(pool)
    .await?;
    Ok(())
}

/// 首次设置操作密码（用 crypto_key 加密后存入 app_settings）。
///
/// 已设置时返回 409，必须改走 `change`（需验证旧密码）：否则任何持有访问令牌的
/// 调用方都能直接覆盖安全码，再用 `hosts/{id}/reveal` 取走全部主机的明文密码与
/// 私钥——安全码作为"令牌之外的第二道门"就形同虚设了。
pub async fn set(pool: &DbPool, key: &[u8; 32], password: &str) -> AppResult<()> {
    if password.is_empty() {
        return Err(AppError::BadRequest(
            "operation password cannot be empty".into(),
        ));
    }
    if is_set(pool).await? {
        return Err(AppError::Conflict(
            "operation password already set, use change to update it".into(),
        ));
    }
    upsert(pool, key, password).await
}

/// 校验操作密码（常量时间比较，防时序攻击）
pub async fn verify(pool: &DbPool, key: &[u8; 32], password: &str) -> AppResult<bool> {
    let v: Option<String> = sqlx::query_scalar("SELECT value FROM app_settings WHERE key = ?")
        .bind(SETTING_OP_PASSWORD)
        .fetch_optional(pool)
        .await?;
    match v {
        Some(stored) => {
            let decrypted = crypto::decrypt(key, &stored)?;
            Ok(decrypted.as_bytes().ct_eq(password.as_bytes()).into())
        }
        None => Ok(false),
    }
}

/// 修改操作密码（需验证旧密码）
pub async fn change(pool: &DbPool, key: &[u8; 32], old: &str, new: &str) -> AppResult<()> {
    if !verify(pool, key, old).await? {
        return Err(AppError::BadRequest("incorrect operation password".into()));
    }
    upsert(pool, key, new).await
}

/// 清除操作密码（需验证当前密码）
pub async fn clear(pool: &DbPool, key: &[u8; 32], password: &str) -> AppResult<()> {
    if !verify(pool, key, password).await? {
        return Err(AppError::BadRequest("incorrect operation password".into()));
    }
    sqlx::query("DELETE FROM app_settings WHERE key = ?")
        .bind(SETTING_OP_PASSWORD)
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::init_pool;

    const KEY: [u8; 32] = [7u8; 32];

    async fn pool() -> (tempfile::TempDir, DbPool) {
        let dir = tempfile::tempdir().unwrap();
        let pool = init_pool(&dir.path().join("test.db")).await.unwrap();
        (dir, pool)
    }

    #[tokio::test]
    async fn set_twice_is_rejected_and_keeps_original() {
        let (_dir, pool) = pool().await;
        assert!(!is_set(&pool).await.unwrap());

        set(&pool, &KEY, "first").await.unwrap();
        assert!(is_set(&pool).await.unwrap());

        // 已设置后再次 set 必须拒绝：否则令牌持有者可覆盖安全码，再用
        // hosts/{id}/reveal 取走全部主机的明文密码与私钥
        let err = set(&pool, &KEY, "attacker").await.unwrap_err();
        assert!(matches!(&err, AppError::Conflict(_)), "unexpected: {err:?}");

        // 原密码仍然有效，说明没有被覆盖
        assert!(verify(&pool, &KEY, "first").await.unwrap());
        assert!(!verify(&pool, &KEY, "attacker").await.unwrap());
    }

    #[tokio::test]
    async fn change_requires_old_password() {
        let (_dir, pool) = pool().await;
        set(&pool, &KEY, "first").await.unwrap();

        let err = change(&pool, &KEY, "wrong", "second").await.unwrap_err();
        assert!(
            matches!(&err, AppError::BadRequest(_)),
            "unexpected: {err:?}"
        );
        assert!(verify(&pool, &KEY, "first").await.unwrap());

        change(&pool, &KEY, "first", "second").await.unwrap();
        assert!(verify(&pool, &KEY, "second").await.unwrap());
        assert!(!verify(&pool, &KEY, "first").await.unwrap());
    }

    #[tokio::test]
    async fn empty_password_rejected_on_set_and_change() {
        let (_dir, pool) = pool().await;

        let err = set(&pool, &KEY, "").await.unwrap_err();
        assert!(
            matches!(&err, AppError::BadRequest(_)),
            "unexpected: {err:?}"
        );
        assert!(!is_set(&pool).await.unwrap());

        set(&pool, &KEY, "first").await.unwrap();
        let err = change(&pool, &KEY, "first", "").await.unwrap_err();
        assert!(
            matches!(&err, AppError::BadRequest(_)),
            "unexpected: {err:?}"
        );
        assert!(verify(&pool, &KEY, "first").await.unwrap());
    }

    #[tokio::test]
    async fn clear_allows_first_set_again() {
        let (_dir, pool) = pool().await;
        set(&pool, &KEY, "first").await.unwrap();

        clear(&pool, &KEY, "first").await.unwrap();
        assert!(!is_set(&pool).await.unwrap());

        // 清除后回到"未设置"状态，可以重新首次设置
        set(&pool, &KEY, "second").await.unwrap();
        assert!(verify(&pool, &KEY, "second").await.unwrap());
    }
}
