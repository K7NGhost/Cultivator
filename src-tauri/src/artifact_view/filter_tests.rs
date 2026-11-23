use super::*;
use crate::artifact_view::filters::{ColumnFilter, Operator};

fn column(key: &str, operator: Operator, value: &str) -> ColumnFilter {
    ColumnFilter {
        key: key.into(),
        operator,
        value: value.into(),
    }
}

#[tokio::test]
async fn searches_all_rows_before_paging_and_reuses_matches_for_sorting_and_paging() {
    let (_folder, source, cache, _path) = fixture().await;
    let rows: Vec<_> = (0..350).map(|id| json!({"id":id,"name":if id == 320 { format!("{}Zoë Needle", "x".repeat(20000)) } else if id == 310 { "Zoë Needle".into() } else { format!("Other {id}") }})).collect();
    add(&source, "one", table(json!(rows))).await;
    let mut request = request(&["one"]);
    build(&source, &cache, &request).await;
    request.query = "zoë NEEDLE".into();
    request.limit = 1;
    let first = page(&cache, &request).await.unwrap();
    assert_eq!(
        (first.total, first.unfiltered_total, first.total_occurrences),
        (2, 350, 2)
    );
    assert_eq!(first.rows[0].values["id"], 310);
    // A later page or sort must not rescan/rebuild the match set.
    sqlx::raw_sql("CREATE TRIGGER reject_filter_rebuild BEFORE DELETE ON view_matches BEGIN SELECT RAISE(FAIL,'filter cache rebuilt'); END;").execute(&cache).await.unwrap();
    request.offset = 1;
    let second = page(&cache, &request).await.unwrap();
    assert_eq!(second.rows[0].values["id"], 320);
    assert!(
        second.shortened,
        "Search must inspect values beyond the displayed excerpt"
    );
    request.offset = 0;
    request.sort_key = Some("id".into());
    request.descending = true;
    assert_eq!(
        page(&cache, &request).await.unwrap().rows[0].values["id"],
        320
    );
    request.query.clear();
    let restored = page(&cache, &request).await.unwrap();
    assert_eq!(restored.total, 350);
    assert_eq!(restored.view_key, first.view_key);
}

#[tokio::test]
async fn combines_global_search_and_column_filters_with_literal_unicode_numeric_and_blank_values() {
    let (_folder, source, cache, _path) = fixture().await;
    let mut payload = table(json!([
        {"id":0,"name":"Zoë 100%_ Alpha","flag":false,"note":null},
        {"id":1,"name":"ZOË 100X alphabet","flag":true,"note":""},
        {"id":2,"name":"Other BETA","flag":0,"note":" "},
        {"id":3,"name":"Other Gamma","flag":1,"note":"value"}
    ]));
    payload["table"]["columns"] = json!([{"key":"id","label":"ID"},{"key":"name","label":"Name"},{"key":"flag","label":"Flag"},{"key":"note","label":"Note"}]);
    add(&source, "one", payload).await;
    let mut request = request(&["one"]);
    build(&source, &cache, &request).await;
    request.query = "zoë".into();
    request.column_filters = vec![
        column("name", Operator::Contains, "%_"),
        column("flag", Operator::Equals, "false"),
        column("id", Operator::Equals, "0"),
    ];
    let found = page(&cache, &request).await.unwrap();
    assert_eq!(found.total, 1);
    assert_eq!(found.rows[0].values["id"], 0);
    request.query = "Name".into();
    request.column_filters.clear();
    assert_eq!(
        page(&cache, &request).await.unwrap().total,
        0,
        "Column keys are not row values"
    );
    request.query.clear();
    for (operator, value, expected) in [
        (Operator::Contains, "ALPH", vec![0, 1]),
        (Operator::NotContains, "alph", vec![2, 3]),
        (Operator::Equals, "OTHER BETA", vec![2]),
        (Operator::NotEquals, "other beta", vec![0, 1, 3]),
        (Operator::StartsWith, "zoë", vec![0, 1]),
        (Operator::EndsWith, "bet", vec![1]),
        (Operator::IsEmpty, "", vec![0, 1, 2]),
        (Operator::IsNotEmpty, "", vec![3]),
    ] {
        request.column_filters = vec![column(
            if matches!(operator, Operator::IsEmpty | Operator::IsNotEmpty) {
                "note"
            } else {
                "name"
            },
            operator,
            value,
        )];
        let ids: Vec<_> = page(&cache, &request)
            .await
            .unwrap()
            .rows
            .iter()
            .map(|row| row.values["id"].as_i64().unwrap())
            .collect();
        assert_eq!(ids, expected);
    }
    request.column_filters = vec![column("not-a-column' OR 1=1", Operator::Contains, "x")];
    assert!(page(&cache, &request)
        .await
        .err()
        .unwrap()
        .contains("Unknown artifact column"));
    request.column_filters = vec![column(
        "name",
        Operator::Equals,
        "'; DROP TABLE view_rows; --",
    )];
    assert_eq!(page(&cache, &request).await.unwrap().total, 0);
    request.column_filters.clear();
    assert_eq!(page(&cache, &request).await.unwrap().total, 4);
}

#[tokio::test]
async fn filters_keep_source_occurrences_and_tags_attached_to_the_original_rows() {
    let _lock = VIEW_LOCK.lock().await;
    let (_folder, source, cache, path) = fixture().await;
    add(
        &source,
        "one",
        table(json!([{"id":1,"name":"Needle"},{"id":2,"name":"Other"}])),
    )
    .await;
    add(&source, "two", table(json!([{"id":1,"name":"Needle"}]))).await;
    let mut request = request(&["one", "two"]);
    build(&source, &cache, &request).await;
    request.query = "needle".into();
    let found = page(&cache, &request).await.unwrap();
    assert_eq!((found.total, found.total_occurrences), (1, 2));
    let row_key = found.rows[0].key.clone();
    let view_key = found.view_key.clone();
    drop(_lock);
    tags::set_artifact_row_tag(
        path.clone(),
        view_key.clone(),
        row_key.clone(),
        "Relevant".into(),
        true,
    )
    .await
    .unwrap();
    let provenance = artifact_row_sources(path.clone(), view_key, row_key.clone(), 0)
        .await
        .unwrap();
    assert_eq!(provenance["total"], 2);
    cache.close().await;
    source.close().await;
    request.tagged_only = true;
    request.column_filters = vec![column("name", Operator::Equals, "Needle")];
    let filtered = view_page_inner(path, request, GENERATION.load(Ordering::Relaxed), None)
        .await
        .unwrap();
    assert_eq!((filtered.total, filtered.total_occurrences), (1, 2));
    assert_eq!(filtered.rows[0].key, row_key);
}
