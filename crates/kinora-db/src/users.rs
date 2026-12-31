//! Accounts and sign-in sessions for the media server. Password hashing and
//! token generation happen in the server; this module stores the results.
//! The local user (id 1) has no password and cannot sign in.

use serde::Serialize;

use crate::{Database, DbError, DbResult, LOCAL_USER_ID, now};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: i64,
    pub name: String,
    pub is_admin: bool,
    pub created_at: i64,
    /// Whether the account can sign in (it has a password).
    pub has_password: bool,
}

const USER_COLUMNS: &str =
    "id, name, is_admin, created_at, password_hash IS NOT NULL AS has_password";

/// A sign-in nobody has used for this long ends, even before it expires.
pub const SESSION_IDLE_SECS: i64 = 14 * 24 * 3600;

/// The administrator can identify and revoke a sign-in without learning
/// another user's bearer token or the digest used to authenticate it.
#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SignIn {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    pub client: Option<String>,
    pub created_at: i64,
    pub last_used_at: i64,
    pub expires_at: i64,
    pub current: bool,
}

impl Database {
    pub async fn active_sign_ins(&self, current: &[u8]) -> DbResult<Vec<SignIn>> {
        let time = now();
        Ok(sqlx::query_as(
            "SELECT s.id, s.user_id, u.name, s.client, s.created_at, s.last_used_at,
                    s.expires_at, s.token_hash = ? AS current
             FROM sessions s JOIN users u ON s.user_id=u.id
             WHERE s.expires_at>? AND s.last_used_at>?
             ORDER BY s.last_used_at DESC, s.id DESC",
        )
        .bind(current)
        .bind(time)
        .bind(time - SESSION_IDLE_SECS)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Also compare the owner and sign-in time. SQLite may reuse a deleted id.
    pub async fn end_sign_in(
        &self,
        id: i64,
        owner: i64,
        created: i64,
        current: &[u8],
    ) -> DbResult<Vec<u8>> {
        sqlx::query_scalar(
            "DELETE FROM sessions WHERE id=? AND user_id=? AND created_at=? AND token_hash<>?
             RETURNING token_hash",
        )
        .bind(id)
        .bind(owner)
        .bind(created)
        .bind(current)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| DbError::not_found("session", id))
    }

    /// A role change requires a fresh password login even when promoting
    /// an account. Recheck the actor under the same writer lock so two
    /// administrators cannot simultaneously remove each other's rights.
    pub async fn change_role(&self, actor: &[u8], id: i64, admin: bool) -> DbResult<User> {
        let mut tx = self.write_tx().await?;
        let time = now();
        let allowed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sessions s JOIN users u ON s.user_id=u.id
             WHERE s.token_hash=? AND s.expires_at>? AND s.last_used_at>?
               AND u.id<>? AND u.is_admin AND u.password_hash IS NOT NULL)",
        )
        .bind(actor)
        .bind(time)
        .bind(time - SESSION_IDLE_SECS)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if !allowed || id == LOCAL_USER_ID {
            return Err(DbError::Invalid("choose a different server account".into()));
        }
        let changed = sqlx::query(
            "UPDATE users SET is_admin=? WHERE id=? AND is_admin<>? AND password_hash IS NOT NULL",
        )
        .bind(admin)
        .bind(id)
        .bind(admin)
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() != 0 {
            sqlx::query("DELETE FROM sessions WHERE user_id=?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        self.get_user(id).await
    }

    pub async fn list_users(&self) -> DbResult<Vec<User>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {USER_COLUMNS} FROM users ORDER BY name COLLATE NOCASE"
        )))
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn get_user(&self, id: i64) -> DbResult<User> {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {USER_COLUMNS} FROM users WHERE id = ?"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| DbError::not_found("user", id))
    }

    /// A user and their password hash, by name (case-insensitive).
    pub async fn user_for_sign_in(&self, name: &str) -> DbResult<Option<(User, String)>> {
        let row: Option<(i64, String, bool, i64, bool, Option<String>)> = sqlx::query_as(
            "SELECT id, name, is_admin, created_at, password_hash IS NOT NULL, password_hash
             FROM users WHERE name = ? COLLATE NOCASE",
        )
        .bind(name)
        .fetch_optional(&self.pool)
        .await?;
        Ok(
            row.and_then(|(id, name, is_admin, created_at, has_password, hash)| {
                Some((
                    User {
                        id,
                        name,
                        is_admin,
                        created_at,
                        has_password,
                    },
                    hash?,
                ))
            }),
        )
    }

    /// Create an account with an already hashed password.
    pub async fn create_user(
        &self,
        name: &str,
        password_hash: &str,
        is_admin: bool,
    ) -> DbResult<User> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err(DbError::Invalid(
                "a user name has 1 to 64 printable characters".into(),
            ));
        }
        let mut tx = self.write_tx().await?;
        let taken: Option<i64> =
            sqlx::query_scalar("SELECT id FROM users WHERE name = ? COLLATE NOCASE")
                .bind(name)
                .fetch_optional(&mut *tx)
                .await?;
        if taken.is_some() {
            return Err(DbError::Invalid(format!("the user name {name:?} is taken")));
        }
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO users (name, password_hash, is_admin, created_at) VALUES (?, ?, ?, ?) RETURNING id",
        )
        .bind(name)
        .bind(password_hash)
        .bind(is_admin)
        .bind(now())
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        self.get_user(id).await
    }

    /// Replace a password hash and end the user's sessions.
    pub async fn set_password_hash(&self, user_id: i64, password_hash: &str) -> DbResult<()> {
        if user_id == LOCAL_USER_ID {
            return Err(DbError::Invalid("the local user has no password".into()));
        }
        let mut tx = self.write_tx().await?;
        let r = sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
            .bind(password_hash)
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
        if r.rows_affected() == 0 {
            return Err(DbError::not_found("user", user_id));
        }
        sqlx::query("DELETE FROM sessions WHERE user_id = ?")
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Delete an account with its sessions and per-user state. The local
    /// user cannot be deleted.
    pub async fn delete_user(&self, user_id: i64) -> DbResult<()> {
        if user_id == LOCAL_USER_ID {
            return Err(DbError::Invalid("the local user cannot be deleted".into()));
        }
        // In one statement, so two deletions at once cannot both pass.
        let r = sqlx::query(
            "DELETE FROM users WHERE id = ?1 AND NOT (
                 is_admin = 1 AND password_hash IS NOT NULL
                 AND (SELECT COUNT(*) FROM users WHERE is_admin = 1 AND password_hash IS NOT NULL) = 1)",
        )
        .bind(user_id)
        .execute(&self.pool)
        .await?;
        if r.rows_affected() == 0 {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = ?)")
                    .bind(user_id)
                    .fetch_one(&self.pool)
                    .await?;
            return Err(if exists {
                DbError::Invalid(
                    "this is the last administrator who can sign in; add another first".into(),
                )
            } else {
                DbError::not_found("user", user_id)
            });
        }
        Ok(())
    }

    /// Whether an administrator who can sign in exists (the server only
    /// listens beyond this computer then).
    pub async fn has_admin_with_password(&self) -> DbResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM users WHERE is_admin = 1 AND password_hash IS NOT NULL)",
        )
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn create_session(
        &self,
        user_id: i64,
        token_hash: &[u8],
        client: Option<&str>,
        lifetime_secs: i64,
    ) -> DbResult<()> {
        let ts = now();
        sqlx::query(
            "INSERT INTO sessions (user_id, token_hash, client, created_at, last_used_at, expires_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(user_id)
        .bind(token_hash)
        .bind(client.map(|c| c.chars().take(200).collect::<String>()))
        .bind(ts)
        .bind(ts)
        .bind(ts + lifetime_secs)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The client name a session signed in with ("Kinora desktop").
    pub async fn session_client(&self, token_hash: &[u8]) -> DbResult<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT client FROM sessions WHERE token_hash = ?")
                .bind(token_hash)
                .fetch_optional(&self.pool)
                .await?
                .flatten(),
        )
    }

    /// The user a token hash belongs to, when the session has not expired
    /// and was used within [`SESSION_IDLE_SECS`]. Records the use at most
    /// once a minute.
    pub async fn session_user(&self, token_hash: &[u8]) -> DbResult<Option<User>> {
        let ts = now();
        let row: Option<(i64, i64)> = sqlx::query_as(
            "SELECT id, user_id FROM sessions
             WHERE token_hash = ? AND expires_at > ? AND last_used_at > ?",
        )
        .bind(token_hash)
        .bind(ts)
        .bind(ts - SESSION_IDLE_SECS)
        .fetch_optional(&self.pool)
        .await?;
        let Some((session, user_id)) = row else {
            return Ok(None);
        };
        sqlx::query("UPDATE sessions SET last_used_at = ? WHERE id = ? AND last_used_at < ? - 60")
            .bind(ts)
            .bind(session)
            .bind(ts)
            .execute(&self.pool)
            .await?;
        Ok(Some(self.get_user(user_id).await?))
    }

    pub async fn delete_session(&self, token_hash: &[u8]) -> DbResult<()> {
        sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
            .bind(token_hash)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Remove expired sessions; returns how many.
    pub async fn prune_sessions(&self) -> DbResult<u64> {
        let ts = now();
        Ok(
            sqlx::query("DELETE FROM sessions WHERE expires_at <= ? OR last_used_at <= ?")
                .bind(ts)
                .bind(ts - SESSION_IDLE_SECS)
                .execute(&self.pool)
                .await?
                .rows_affected(),
        )
    }
}

impl Database {
    /// Public device identifiers are separate from session tokens.
    pub async fn devices(&self, current: &[u8]) -> DbResult<Vec<(i64, String, i64)>> {
        let time = now();
        Ok(sqlx::query_as(
            "SELECT id, COALESCE(client,'Kinora'), last_used_at FROM sessions
             WHERE user_id=? AND token_hash<>? AND expires_at>? AND last_used_at>?
             ORDER BY last_used_at DESC",
        )
        .bind(self.user_id())
        .bind(current)
        .bind(time)
        .bind(time - SESSION_IDLE_SECS)
        .fetch_all(&self.pool)
        .await?)
    }
    pub async fn revoke_device(&self, id: i64, current: &[u8]) -> DbResult<()> {
        sqlx::query("DELETE FROM sessions WHERE user_id=? AND id=? AND token_hash<>?")
            .bind(self.user_id())
            .bind(id)
            .bind(current)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
