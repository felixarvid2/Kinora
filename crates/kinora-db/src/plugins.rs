//! Installed plugins and the permissions the user granted them.
//!
//! The manifest is kept as JSON so the plugin's own record of what it
//! asked for is at hand without reading its folder; permissions are
//! strings such as `network:api.example.org`, checked by the plugin host.

use serde::Serialize;

use crate::{Database, DbError, DbResult, now};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugin {
    pub id: String,
    pub version: String,
    pub enabled: bool,
    pub manifest: serde_json::Value,
    pub granted_permissions: Vec<String>,
    pub installed_at: i64,
}

type Row = (String, String, bool, String, String, i64);

fn from_row(
    (id, version, enabled, manifest, granted, installed_at): Row,
) -> DbResult<InstalledPlugin> {
    Ok(InstalledPlugin {
        id,
        version,
        enabled,
        manifest: serde_json::from_str(&manifest)
            .map_err(|e| DbError::Invalid(format!("plugin manifest: {e}")))?,
        granted_permissions: serde_json::from_str(&granted)
            .map_err(|e| DbError::Invalid(format!("plugin permissions: {e}")))?,
        installed_at,
    })
}

impl Database {
    /// Record a plugin, or replace the record of the same id (an update),
    /// enabled and with exactly `granted`.
    pub async fn save_plugin(
        &self,
        id: &str,
        version: &str,
        manifest: &serde_json::Value,
        granted: &[String],
    ) -> DbResult<InstalledPlugin> {
        let granted = serde_json::to_string(granted).expect("strings serialise");
        let row: Row = sqlx::query_as("INSERT INTO plugins (id, version, enabled, manifest, granted_permissions, installed_at)
             VALUES (?1, ?2, 1, ?3, ?4, ?5)
             ON CONFLICT (id) DO UPDATE SET version = ?2, enabled = 1, manifest = ?3,
                 granted_permissions = ?4, installed_at = ?5
             RETURNING id, version, enabled, manifest, granted_permissions, installed_at")
        .bind(id)
        .bind(version)
        .bind(manifest.to_string())
        .bind(granted)
        .bind(now())
        .fetch_one(&self.pool)
        .await?;
        from_row(row)
    }

    pub async fn plugins(&self) -> DbResult<Vec<InstalledPlugin>> {
        let rows: Vec<Row> = sqlx::query_as("SELECT id, version, enabled, manifest, granted_permissions, installed_at FROM plugins ORDER BY id")
            .fetch_all(&self.pool)
            .await?;
        rows.into_iter().map(from_row).collect()
    }

    pub async fn plugin(&self, id: &str) -> DbResult<Option<InstalledPlugin>> {
        let row: Option<Row> =
            sqlx::query_as("SELECT id, version, enabled, manifest, granted_permissions, installed_at FROM plugins WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        row.map(from_row).transpose()
    }

    pub async fn set_plugin_enabled(&self, id: &str, enabled: bool) -> DbResult<()> {
        let done = sqlx::query("UPDATE plugins SET enabled = ? WHERE id = ?")
            .bind(enabled)
            .bind(id)
            .execute(&self.pool)
            .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::not_found("plugin", id));
        }
        Ok(())
    }

    pub async fn remove_plugin(&self, id: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM plugins WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
