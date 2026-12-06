//! Installed plugins and their granted permissions.

use kinora_db::Database;
use serde_json::json;

#[tokio::test]
async fn plugins_are_recorded_with_what_was_granted() {
    let db = Database::open_in_memory().await.unwrap();
    assert!(db.plugins().await.unwrap().is_empty());
    let manifest = json!({ "id": "org.example.films", "name": "Films" });
    let p = db
        .save_plugin(
            "org.example.films",
            "0.1.0",
            &manifest,
            &["network:api.example.org".into()],
        )
        .await
        .unwrap();
    assert!(p.enabled);
    assert_eq!(p.granted_permissions, ["network:api.example.org"]);
    assert_eq!(p.manifest, manifest);

    db.set_plugin_enabled("org.example.films", false)
        .await
        .unwrap();
    assert!(
        !db.plugin("org.example.films")
            .await
            .unwrap()
            .unwrap()
            .enabled
    );
    assert!(
        db.set_plugin_enabled("org.example.other", true)
            .await
            .is_err()
    );

    // An update replaces the version and the grants, and enables it again.
    let p = db
        .save_plugin("org.example.films", "0.2.0", &manifest, &[])
        .await
        .unwrap();
    assert_eq!((p.version.as_str(), p.enabled), ("0.2.0", true));
    assert!(p.granted_permissions.is_empty());
    assert_eq!(db.plugins().await.unwrap().len(), 1);

    db.remove_plugin("org.example.films").await.unwrap();
    assert!(db.plugin("org.example.films").await.unwrap().is_none());
}
