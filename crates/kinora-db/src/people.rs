//! People pages: everyone credited on an item, and what they appear in.

use serde::Serialize;

use crate::{Database, DbError, DbResult, ItemQuery, ItemSummary};

/// id, name, photo_path, provider, external_id
type PersonRow = (i64, String, Option<String>, Option<String>, Option<String>);

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonCredit {
    pub item: ItemSummary,
    pub role: String,
    pub character: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonDetail {
    pub id: i64,
    pub name: String,
    pub photo_path: Option<String>,
    /// Where the person comes from, e.g. `tmdb`, with their id there.
    pub provider: Option<String>,
    pub external_id: Option<String>,
    /// Newest first.
    pub credits: Vec<PersonCredit>,
}

impl Database {
    pub async fn person(&self, id: i64) -> DbResult<PersonDetail> {
        let row: Option<PersonRow> = sqlx::query_as(
            "SELECT id, name, photo_path, provider, external_id FROM people WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        let (id, name, photo_path, provider, external_id) =
            row.ok_or_else(|| DbError::not_found("person", id))?;
        let roles: Vec<(i64, String, Option<String>)> = sqlx::query_as(
            "SELECT item_id, role, character FROM credits WHERE person_id = ? ORDER BY position",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        let items = self
            .list_items(&ItemQuery {
                person_id: Some(id),
                sort: crate::ItemSort::Year,
                descending: true,
                limit: Some(1000),
                ..Default::default()
            })
            .await?;
        let mut credits = Vec::new();
        for item in items {
            // Someone can be both director and writer of one film: one entry, roles joined.
            let mine: Vec<&(i64, String, Option<String>)> =
                roles.iter().filter(|r| r.0 == item.id).collect();
            if mine.is_empty() {
                continue;
            }
            let role = mine
                .iter()
                .map(|r| r.1.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let character = mine.iter().find_map(|r| r.2.clone());
            credits.push(PersonCredit {
                item,
                role,
                character,
            });
        }
        Ok(PersonDetail {
            id,
            name,
            photo_path,
            provider,
            external_id,
            credits,
        })
    }
}
