use kinora_core::AppSettings;

use crate::{Database, DbResult, now};

impl Database {
    /// Load settings, falling back to defaults for anything not stored.
    pub async fn load_settings(&self) -> DbResult<AppSettings> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT key, value FROM settings WHERE key LIKE 'app.%'")
                .fetch_all(&self.pool)
                .await?;
        let mut settings = AppSettings::default();
        for (key, value) in rows {
            let section = key.trim_start_matches("app.");
            let parsed = serde_json::from_str(&value)
                .map_err(crate::DbError::from)
                .and_then(|v| settings.apply_section(section, v).map_err(Into::into));
            match parsed {
                Ok(()) => {}
                // A corrupt section must not stop the app from starting.
                Err(e) => tracing::warn!(%key, error = %e, "ignoring unreadable settings section"),
            }
        }
        Ok(settings)
    }

    /// Validate and store all settings in one transaction.
    pub async fn save_settings(&self, settings: &AppSettings) -> DbResult<()> {
        settings.validate()?;
        let mut tx = self.pool.begin().await?;
        let ts = now();
        for section in AppSettings::SECTIONS {
            let value = settings.section_json(section).expect("known section");
            sqlx::query(
                "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            )
            .bind(format!("app.{section}"))
            .bind(value.to_string())
            .bind(ts)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn settings_round_trip() {
        let db = Database::open_in_memory().await.unwrap();
        assert_eq!(db.load_settings().await.unwrap(), AppSettings::default());
        let mut s = AppSettings::default();
        s.playback.default_volume = 70;
        s.metadata.online_lookup = false;
        db.save_settings(&s).await.unwrap();
        assert_eq!(db.load_settings().await.unwrap(), s);
    }

    #[tokio::test]
    async fn invalid_settings_are_rejected() {
        let db = Database::open_in_memory().await.unwrap();
        let mut s = AppSettings::default();
        s.playback.default_speed = 0.0;
        assert!(db.save_settings(&s).await.is_err());
    }

    #[tokio::test]
    async fn corrupt_section_falls_back_to_default() {
        let db = Database::open_in_memory().await.unwrap();
        sqlx::query("INSERT INTO settings (key, value, updated_at) VALUES ('app.playback', '{\"default_volume\": \"loud\"}', 0)")
            .execute(db.pool())
            .await
            .unwrap();
        assert_eq!(
            db.load_settings().await.unwrap().playback.default_volume,
            100
        );
    }
}
