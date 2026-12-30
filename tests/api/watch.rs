use reqwest::StatusCode;

use crate::common::TestApp;

#[tokio::test]
async fn watch_stats_sum_all_matching_videos_without_limit() {
    let app = TestApp::new().await.expect("app");

    let videos: Vec<_> = (0..12)
        .map(|i| {
            serde_json::json!({
                "video_id": format!("video{i:02}0123"),
                "channel_id": "UC111",
                "channel_title": "Channel 1",
                "channel_thumbnail_url": null,
                "title": format!("Video {i}"),
                "thumbnail_url": null,
                "published_at": 1714561800 + i,
                "duration_seconds": 100 + i,
                "published_label": null
            })
        })
        .chain(std::iter::once(serde_json::json!({
            "video_id": "other000123",
            "channel_id": "UC222",
            "channel_title": "Channel 2",
            "channel_thumbnail_url": null,
            "title": "Other",
            "thumbnail_url": null,
            "published_at": 1714561900,
            "duration_seconds": 9999,
            "published_label": null
        })))
        .collect();

    let resp = app
        .client
        .post(app.url("/api/save_videos"))
        .json(&serde_json::json!({ "videos": videos }))
        .send()
        .await
        .expect("save videos");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.json::<usize>().await.expect("count"), 13);

    let resp = app
        .client
        .post(app.url("/api/watch_load_page"))
        .json(&serde_json::json!({
            "video_id": "video000123",
            "filters": { "channel": "UC111" }
        }))
        .send()
        .await
        .expect("load watch page");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value = resp.json().await.expect("json");
    let stats = &body["stats"];
    assert_eq!(stats["video_count"], 12);
    assert_eq!(
        stats["total_duration_seconds"],
        12 * 100 + (0..12).sum::<i64>()
    );
    assert_eq!(body["queue"].as_array().expect("queue").len(), 10);

    let resp = app
        .client
        .post(app.url("/api/watch_load_page"))
        .json(&serde_json::json!({
            "video_id": "video000123",
            "filters": {}
        }))
        .send()
        .await
        .expect("load watch page all");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value = resp.json().await.expect("json");
    assert_eq!(body["stats"]["video_count"], 13);
    assert_eq!(
        body["stats"]["total_duration_seconds"],
        12 * 100 + (0..12).sum::<i64>() + 9999
    );

    app.shutdown().await;
}
