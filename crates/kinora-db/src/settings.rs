use kinora_core::AppSettings;

use crate::{Database, DbResult, now};

impl Database {
    /// Load settings, falling back to the default for anything not stored
    /// and for each field that cannot be used. The result is always valid.
    pub async fn load_settings(&self) -> DbResult<AppSettings> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT key, value FROM settings WHERE key LIKE 'app.%'")
                .fetch_all(&self.pool)
                .await?;
        let mut sections = Vec::new();
        for (key, value) in &rows {
            match serde_json::from_str(value) {
                Ok(v) => sections.push((key.trim_start_matches("app."), v)),
                // A corrupt section must not stop the app from starting.
                Err(e) => tracing::warn!(%key, error = %e, "ignoring unreadable settings section"),
            }
        }
        let (settings, replaced) = AppSettings::load(sections);
        for what in replaced {
            tracing::warn!("a stored setting could not be used, its default applies: {what}");
        }
        Ok(settings)
    }

    /// Validate and store all settings in one transaction.
    pub async fn save_settings(&self, settings: &AppSettings) -> DbResult<()> {
        settings.validate()?;
        let mut tx = self.write_tx().await?;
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

    #[tokio::test]
    async fn one_bad_field_does_not_lose_the_others() {
        let db = Database::open_in_memory().await.unwrap();
        sqlx::query("INSERT INTO settings (key, value, updated_at) VALUES
            ('app.playback', '{\"default_volume\": 1000, \"default_speed\": 1.5, \"old_field\": 1}', 0),
            ('app.metadata', '{\"language\": \"\", \"online_lookup\": false}', 0),
            ('app.interface', '[1, 2]', 0)")
            .execute(db.pool())
            .await
            .unwrap();
        let s = db.load_settings().await.unwrap();
        assert_eq!(
            (s.playback.default_volume, s.playback.default_speed),
            (100, 1.5)
        );
        assert_eq!(s.metadata.language, "en-US");
        assert!(!s.metadata.online_lookup);
        assert_eq!(s.interface, AppSettings::default().interface);
        db.save_settings(&s).await.unwrap();
    }
}
