//! Saved network locations.

use kinora_db::Database;

#[tokio::test]
async fn network_sources_are_saved_without_passwords() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("k.db")).await.unwrap();
    let nas = db
        .add_network_source(
            " NAS ",
            "smb",
            "smb://nas.local/media",
            Some("anna"),
            Some("network-source-ab"),
        )
        .await
        .unwrap();
    assert_eq!(
        (nas.name.as_str(), nas.username.as_deref()),
        ("NAS", Some("anna"))
    );
    let guest = db
        .add_network_source("Attic", "smb", "smb://attic/share", Some(""), None)
        .await
        .unwrap();
    assert_eq!(guest.username, None, "an empty user name is stored as none");
    assert!(
        db.add_network_source("  ", "smb", "smb://x/y", None, None)
            .await
            .is_err()
    );
    assert!(
        db.add_network_source("X", "gopher", "gopher://x", None, None)
            .await
            .is_err()
    );

    let names: Vec<String> = db
        .list_network_sources()
        .await
        .unwrap()
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(names, ["Attic", "NAS"]);
    // The keychain reference stays in the backend.
    let json = serde_json::to_string(&db.get_network_source(nas.id).await.unwrap()).unwrap();
    assert!(
        !json.contains("network-source-ab") && json.contains("\"username\":\"anna\""),
        "{json}"
    );

    db.rename_network_source(nas.id, "Living room NAS")
        .await
        .unwrap();
    assert_eq!(
        db.get_network_source(nas.id).await.unwrap().name,
        "Living room NAS"
    );
    let removed = db.remove_network_source(nas.id).await.unwrap();
    assert_eq!(removed.credential_ref.as_deref(), Some("network-source-ab"));
    assert!(db.get_network_source(nas.id).await.is_err());
    assert!(db.remove_network_source(nas.id).await.is_err());
}
