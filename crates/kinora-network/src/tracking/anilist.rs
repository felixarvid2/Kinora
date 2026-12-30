use super::*;
use serde_json::json;

const ENTRY: &str = "query ($id:Int!) {
  Media(id:$id, type:ANIME) {
    id title { romaji english native } episodes format
    mediaListEntry { progress status }
  }
}";
const UPDATE: &str = "mutation ($id:Int!, $progress:Int!, $status:MediaListStatus!) {
  SaveMediaListEntry(mediaId:$id, progress:$progress, status:$status) { progress status }
}";

#[derive(PartialEq, Eq)]
pub struct Anime {
    pub id: u32,
    pub title: String,
    pub count: Option<u32>,
    pub progress: u32,
    pub status: Option<String>,
}

impl Anime {
    /// Never change a paused, dropped, completed or actively rewatched entry.
    pub fn can_advance(&self, progress: u32) -> bool {
        progress > self.progress
            && progress <= 9999
            && self.count.is_none_or(|n| progress <= n)
            && matches!(self.status.as_deref(), None | Some("CURRENT" | "PLANNING"))
    }

    pub fn completed(&self) -> bool {
        self.status.as_deref() == Some("COMPLETED")
    }
}

fn number(value: &Value) -> Result<u32> {
    value
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .ok_or(INVALID)
}

impl Tracker {
    async fn graph(&self, access: &str, query: &str, variables: Value) -> Result<Value> {
        let mut response = send(
            self.http
                .post(self.anime)
                .bearer_auth(token(access)?)
                .json(&json!({"query":query,"variables":variables})),
        )
        .await?;
        if response["errors"].as_array().is_some_and(|e| !e.is_empty())
            || !response["data"].is_object()
        {
            return Err(INVALID);
        }
        Ok(response["data"].take())
    }

    pub async fn ani_login(&self, access: &str) -> Result<Credentials> {
        let access = token(access.trim())?;
        let data = self
            .graph(access, "query { Viewer { id name } }", json!({}))
            .await?;
        let name = label(&data["Viewer"]["name"])?;
        Ok(Credentials {
            name,
            access: access.into(),
            trakt: None,
        })
    }

    pub async fn anime(&self, account: &Credentials, id: u32, movie: bool) -> Result<Anime> {
        if account.provider() != Provider::AniList {
            return Err(AUTH);
        }
        if id == 0 || id > i32::MAX as u32 {
            return Err(MISSING);
        }
        let data = self.graph(&account.access, ENTRY, json!({"id":id})).await?;
        let item = &data["Media"];
        if number(&item["id"])? != id || item.get("mediaListEntry").is_none() {
            return Err(INVALID);
        }
        let entry = &item["mediaListEntry"];
        let (progress, status) = if entry.is_null() {
            (0, None)
        } else {
            (number(&entry["progress"])?, Some(label(&entry["status"])?))
        };
        let count = if item["episodes"].is_null() {
            None
        } else {
            Some(number(&item["episodes"])?)
        };
        if movie && count.is_some_and(|n| n != 1) || !movie && item["format"] == "MOVIE" {
            return Err(MISSING);
        }
        let title = ["english", "romaji", "native"]
            .iter()
            .find_map(|k| label(&item["title"][k]).ok())
            .ok_or(INVALID)?;
        Ok(Anime {
            id,
            title,
            count,
            progress,
            status,
        })
    }

    pub async fn advance(&self, account: &Credentials, entry: &Anime, progress: u32) -> Result<()> {
        if account.provider() != Provider::AniList {
            return Err(AUTH);
        }
        if !entry.can_advance(progress) {
            return Err("watch_changed");
        }
        let status = if Some(progress) == entry.count {
            "COMPLETED"
        } else {
            "CURRENT"
        };
        let data = self
            .graph(
                &account.access,
                UPDATE,
                json!({"id":entry.id,"progress":progress,"status":status}),
            )
            .await
            .map_err(|_| UNCERTAIN)?;
        let result = &data["SaveMediaListEntry"];
        if result["progress"] != progress || result["status"] != status {
            return Err(UNCERTAIN);
        }
        Ok(())
    }
}
