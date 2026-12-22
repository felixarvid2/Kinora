//! Merging, splitting and moving items; the corrections survive rescans.

use kinora_core::LibraryKind;
use kinora_db::{Database, FileRecord, ItemEdit, ItemPlacement, ItemQuery};

async fn file(db: &Database, lib: i64, folder: i64, path: &str) -> i64 {
    db.upsert_file(&FileRecord {
        library_id: lib,
        folder_id: Some(folder),
        path: path.into(),
        size_bytes: 1,
        modified_at: 1,
        kind: "video".into(),
        ..Default::default()
    })
    .await
    .unwrap()
}

fn movie(title: &str, year: i32) -> ItemPlacement {
    ItemPlacement::Movie {
        title: title.into(),
        year: Some(year),
    }
}

fn episode(show: &str, season: i32, episode: i32) -> ItemPlacement {
    ItemPlacement::Episode {
        show: show.into(),
        show_year: None,
        season,
        episode,
        episode_end: None,
        title: None,
    }
}

async fn titles(db: &Database, kind: &str) -> Vec<String> {
    db.list_items(&ItemQuery {
        kinds: vec![kind.into()],
        ..Default::default()
    })
    .await
    .unwrap()
    .into_iter()
    .map(|i| i.title)
    .collect()
}

#[tokio::test]
async fn merged_movies_keep_files_state_and_lists() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("M", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let fa = file(&db, lib, folder, "/m/Heat (1995).mkv").await;
    let fb = file(&db, lib, folder, "/m/heat.1995.directors.cut.mkv").await;
    let a = db.place_file(lib, fa, &movie("Heat", 1995)).await.unwrap();
    let b = db
        .place_file(lib, fb, &movie("Heat Directors Cut", 1995))
        .await
        .unwrap();
    db.set_favorite(b, true).await.unwrap();
    db.set_watched(b, true).await.unwrap();
    let coll = db.create_collection("Crime", None, None).await.unwrap();
    db.add_to_collection(coll, &[b]).await.unwrap();
    let pl = db.create_playlist("Tonight", None).await.unwrap();
    db.add_to_playlist(pl, &[b]).await.unwrap();

    assert!(db.merge_items(a, a).await.is_err());
    db.merge_items(a, b).await.unwrap();

    assert_eq!(titles(&db, "movie").await, ["Heat"]);
    let d = db.item_detail(a).await.unwrap();
    assert_eq!(d.files.len(), 2, "both files are versions now");
    assert!(d.summary.favorite && d.summary.watched);
    assert_eq!(db.collection_items(coll).await.unwrap()[0].id, a);
    assert_eq!(
        db.playlist_entries(pl).await.unwrap()[0]
            .item
            .as_ref()
            .unwrap()
            .id,
        a
    );
    assert!(db.item_detail(b).await.is_err());

    // A new file named like the merged item joins the target.
    let fc = file(&db, lib, folder, "/m/Heat Directors Cut (1995) - 4K.mkv").await;
    assert_eq!(
        db.place_file(lib, fc, &movie("Heat Directors Cut", 1995))
            .await
            .unwrap(),
        a
    );

    // Splitting a version off gives it its own item, and the item it left
    // keeps its other files.
    assert!(db.split_file(a, 999).await.is_err());
    let split = db.split_file(a, fb).await.unwrap();
    assert_ne!(split, a);
    assert_eq!(db.item_detail(split).await.unwrap().files.len(), 1);
    assert_eq!(db.item_detail(a).await.unwrap().files.len(), 2);
    // A rescan does not regroup it: the scan places only unlinked files,
    // and the split file is linked.
    assert_eq!(db.prune_empty_items(lib).await.unwrap(), 0);
    assert_eq!(titles(&db, "movie").await.len(), 2);
}

#[tokio::test]
async fn merged_shows_merge_seasons_and_episodes() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    let folder = db.add_library_folder(lib, "/tv").await.unwrap().id;
    let place = async |path: &str, p: ItemPlacement| {
        let f = file(&db, lib, folder, path).await;
        db.place_file(lib, f, &p).await.unwrap()
    };
    let a1 = place("/tv/Office/S01E01.mkv", episode("The Office", 1, 1)).await;
    let _a2 = place("/tv/Office/S01E02.mkv", episode("The Office", 1, 2)).await;
    let b2 = place(
        "/tv/Office US/S01E02.720p.mkv",
        episode("The Office US", 1, 2),
    )
    .await;
    let _b3 = place("/tv/Office US/S02E01.mkv", episode("The Office US", 2, 1)).await;
    db.set_watched(b2, true).await.unwrap();
    let show_a = db.item_detail(a1).await.unwrap().ancestors[0].id;
    let show_b = db.item_detail(b2).await.unwrap().ancestors[0].id;

    // Kinds must match.
    let season_a = db.item_detail(a1).await.unwrap().ancestors[1].id;
    assert!(db.merge_items(show_a, season_a).await.is_err());

    db.merge_items(show_a, show_b).await.unwrap();
    assert_eq!(titles(&db, "show").await, ["The Office"]);
    let seasons = db
        .list_items(&ItemQuery {
            parent_id: Some(show_a),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(seasons.len(), 2, "season 1 merged, season 2 moved over");
    let episodes = titles(&db, "episode").await;
    assert_eq!(
        episodes.len(),
        3,
        "S01E02 is one episode with two files: {episodes:?}"
    );
    let s1e2 = db
        .list_items(&ItemQuery {
            kinds: vec!["episode".into()],
            ..Default::default()
        })
        .await
        .unwrap()
        .into_iter()
        .find(|e| e.episode_number == Some(2) && e.season_number == Some(1))
        .unwrap();
    let d = db.item_detail(s1e2.id).await.unwrap();
    assert_eq!(d.files.len(), 2);
    assert!(d.summary.watched, "watch state of the merged episode kept");
}

#[tokio::test]
async fn an_episode_moves_to_another_show() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    let folder = db.add_library_folder(lib, "/tv").await.unwrap().id;
    let f1 = file(&db, lib, folder, "/tv/Lights/S01E01.mkv").await;
    let f2 = file(&db, lib, folder, "/tv/Misc/Lights.Special.mkv").await;
    let e1 = db
        .place_file(lib, f1, &episode("Northern Lights", 1, 1))
        .await
        .unwrap();
    let stray = db
        .place_file(lib, f2, &episode("Misc", 1, 1))
        .await
        .unwrap();
    let lights = db.item_detail(e1).await.unwrap().ancestors[0].id;

    let moved = db.move_episode(stray, lights, 0, 1).await.unwrap();
    assert_eq!(moved, stray);
    let d = db.item_detail(stray).await.unwrap();
    assert_eq!(d.ancestors[0].id, lights);
    assert_eq!(d.ancestors[1].title, "Specials");
    assert_eq!(
        titles(&db, "show").await,
        ["Northern Lights"],
        "the empty show is gone"
    );

    // Onto an existing episode: the two become one.
    let merged = db.move_episode(stray, lights, 1, 1).await.unwrap();
    assert_eq!(merged, e1);
    assert_eq!(db.item_detail(e1).await.unwrap().files.len(), 2);
    assert!(
        db.move_episode(e1, e1, 1, 1).await.is_err(),
        "the target must be a show"
    );
}

/// What a rescan does to files it already knows: every one is still linked,
/// so none is placed again, and no item has become empty.
async fn assert_rescan_changes_nothing(db: &Database, lib: i64, folder: i64) {
    let files = db.files_in_folder(folder).await.unwrap();
    assert!(files.iter().all(|f| f.linked), "{files:?}");
    assert_eq!(db.prune_empty_items(lib).await.unwrap(), 0);
}

fn message<T: std::fmt::Debug>(result: Result<T, kinora_db::DbError>) -> String {
    result.unwrap_err().to_string()
}

#[tokio::test]
async fn merges_that_make_no_sense_are_refused_and_change_nothing() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("Mix", LibraryKind::Other)
        .await
        .unwrap()
        .id;
    let other = db
        .create_library("Two", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let folder2 = db.add_library_folder(other, "/n").await.unwrap().id;
    let f = file(&db, lib, folder, "/m/Heat.mkv").await;
    let film = db.place_file(lib, f, &movie("Heat", 1995)).await.unwrap();
    let f = file(&db, other, folder2, "/n/Heat.mkv").await;
    let elsewhere = db.place_file(other, f, &movie("Heat", 1995)).await.unwrap();
    let mut seasons = Vec::new();
    let mut show = 0;
    for season in [1, 2] {
        let f = file(&db, lib, folder, &format!("/m/Lights/S0{season}E01.mkv")).await;
        let e = db
            .place_file(lib, f, &episode("Lights", season, 1))
            .await
            .unwrap();
        let d = db.item_detail(e).await.unwrap();
        show = d.ancestors[0].id;
        seasons.push(d.ancestors[1].id);
    }

    assert!(message(db.merge_items(film, film).await).contains("with itself"));
    for (target, source) in [(show, film), (film, show), (film, elsewhere)] {
        let m = message(db.merge_items(target, source).await);
        assert!(m.contains("same kind in the same library"), "{m}");
    }
    // Both seasons have an episode 1; merging them would make the two
    // different episodes versions of each other.
    let m = message(db.merge_items(seasons[0], seasons[1]).await);
    assert!(m.contains("same number"), "{m}");
    assert!(message(db.merge_items(film, 9999).await).contains("9999"));

    assert_eq!(titles(&db, "movie").await.len(), 2);
    assert_eq!(titles(&db, "season").await.len(), 2);
    assert_eq!(titles(&db, "episode").await.len(), 2);
    assert_rescan_changes_nothing(&db, lib, folder).await;
}

#[tokio::test]
async fn a_merge_keeps_the_targets_locked_fields() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("M", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let fa = file(&db, lib, folder, "/m/a.mkv").await;
    let fb = file(&db, lib, folder, "/m/b.mkv").await;
    let a = db.place_file(lib, fa, &movie("Heat", 1995)).await.unwrap();
    let b = db.place_file(lib, fb, &movie("Hetta", 1995)).await.unwrap();
    db.edit_item(
        a,
        &ItemEdit {
            overview: Some("Mine".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    db.edit_item(
        b,
        &ItemEdit {
            overview: Some("Theirs".into()),
            tagline: Some("Gone".into()),
            genres: Some(vec!["Crime".into()]),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    db.merge_items(a, b).await.unwrap();
    let d = db.item_detail(a).await.unwrap();
    assert_eq!(d.summary.title, "Heat");
    assert_eq!(d.summary.overview.as_deref(), Some("Mine"));
    assert_eq!(
        d.locked_fields,
        ["overview"],
        "the source's locks go with it"
    );
    assert_eq!(d.tagline, None);
    assert_eq!(d.genres, ["Crime"], "genres are added together");
    assert_eq!(d.files.len(), 2);
    assert_rescan_changes_nothing(&db, lib, folder).await;
}

#[tokio::test]
async fn the_last_file_of_an_item_cannot_be_split_off() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db
        .create_library("M", LibraryKind::Movies)
        .await
        .unwrap()
        .id;
    let folder = db.add_library_folder(lib, "/m").await.unwrap().id;
    let fa = file(&db, lib, folder, "/m/Heat.mkv").await;
    let fb = file(&db, lib, folder, "/m/Heat 4K.mkv").await;
    let a = db.place_file(lib, fa, &movie("Heat", 1995)).await.unwrap();
    db.place_file(lib, fb, &movie("Heat", 1995)).await.unwrap();

    let split = db.split_file(a, fb).await.unwrap();
    for (item, f) in [(a, fa), (split, fb)] {
        let m = message(db.split_file(item, f).await);
        assert!(m.contains("nothing to split"), "{m}");
        assert_eq!(db.item_detail(item).await.unwrap().files.len(), 1);
    }
    assert_rescan_changes_nothing(&db, lib, folder).await;
}

#[tokio::test]
async fn moving_onto_a_taken_number_merges_and_keeps_both_files() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    let folder = db.add_library_folder(lib, "/tv").await.unwrap().id;
    let mut ids = Vec::new();
    for n in 1..=3 {
        let f = file(&db, lib, folder, &format!("/tv/Lights/S01E0{n}.mkv")).await;
        ids.push(
            db.place_file(lib, f, &episode("Lights", 1, n))
                .await
                .unwrap(),
        );
    }
    let show = db.item_detail(ids[0]).await.unwrap().ancestors[0].id;
    db.set_watched(ids[2], true).await.unwrap();
    db.edit_item(
        ids[0],
        &ItemEdit {
            title: Some("Pilot".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // To where it already is: nothing happens.
    assert_eq!(db.move_episode(ids[1], show, 1, 2).await.unwrap(), ids[1]);
    assert_eq!(titles(&db, "episode").await.len(), 3);

    // Onto episode 1, which stays and keeps its name.
    assert_eq!(db.move_episode(ids[2], show, 1, 1).await.unwrap(), ids[0]);
    let d = db.item_detail(ids[0]).await.unwrap();
    assert_eq!(d.summary.title, "Pilot");
    assert_eq!(d.files.len(), 2);
    assert!(d.summary.watched);
    assert_eq!(titles(&db, "episode").await.len(), 2);
    assert_rescan_changes_nothing(&db, lib, folder).await;

    assert!(message(db.move_episode(ids[1], show, -1, 1).await).contains("negative"));
    assert!(db.move_episode(ids[1], 9999, 1, 1).await.is_err());
}

#[tokio::test]
async fn a_file_with_two_episodes_keeps_its_length_when_moved() {
    let db = Database::open_in_memory().await.unwrap();
    let lib = db.create_library("TV", LibraryKind::Tv).await.unwrap().id;
    let folder = db.add_library_folder(lib, "/tv").await.unwrap().id;
    let f = file(&db, lib, folder, "/tv/Lights/S01E01E02.mkv").await;
    let id = db
        .place_file(
            lib,
            f,
            &ItemPlacement::Episode {
                show: "Lights".into(),
                show_year: None,
                season: 1,
                episode: 1,
                episode_end: Some(2),
                title: None,
            },
        )
        .await
        .unwrap();
    let show = db.item_detail(id).await.unwrap().ancestors[0].id;
    db.move_episode(id, show, 2, 5).await.unwrap();
    let s = db.item_detail(id).await.unwrap().summary;
    assert_eq!(
        (s.season_number, s.episode_number, s.episode_number_end),
        (Some(2), Some(5), Some(6))
    );
    assert_eq!(
        titles(&db, "season").await,
        ["Season 2"],
        "season 1 is empty and gone"
    );
    assert_rescan_changes_nothing(&db, lib, folder).await;
}
