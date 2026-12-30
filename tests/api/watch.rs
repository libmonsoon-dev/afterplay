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

#[tokio::test]
async fn watch_type_filter_applies_to_queue_stats_and_first_video() {
    let app = TestApp::new().await.expect("app");

    let videos = serde_json::json!([
        {
            "video_id": "short00123",
            "channel_id": "UC111",
            "channel_title": "Channel 1",
            "channel_thumbnail_url": null,
            "title": "Short 1",
            "thumbnail_url": null,
            "published_at": 1714561900,
            "duration_seconds": 30,
            "video_type": 1
        },
        {
            "video_id": "short00223",
            "channel_id": "UC111",
            "channel_title": "Channel 1",
            "channel_thumbnail_url": null,
            "title": "Short 2",
            "thumbnail_url": null,
            "published_at": 1714561800,
            "duration_seconds": 45,
            "video_type": 1
        },
        {
            "video_id": "video00123",
            "channel_id": "UC111",
            "channel_title": "Channel 1",
            "channel_thumbnail_url": null,
            "title": "Video",
            "thumbnail_url": null,
            "published_at": 1714561850,
            "duration_seconds": 600,
            "video_type": 0
        },
        {
            "video_id": "live000123",
            "channel_id": "UC111",
            "channel_title": "Channel 1",
            "channel_thumbnail_url": null,
            "title": "Live",
            "thumbnail_url": null,
            "published_at": 1714561700,
            "duration_seconds": 3600,
            "video_type": 2
        }
    ]);
    let resp = app
        .client
        .post(app.url("/api/save_videos"))
        .json(&serde_json::json!({ "videos": videos }))
        .send()
        .await
        .expect("save videos");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.json::<usize>().await.expect("count"), 4);

    let resp = app
        .client
        .post(app.url("/api/watch_load_page"))
        .json(&serde_json::json!({
            "video_id": "short00123",
            "filters": { "video_type": "short" }
        }))
        .send()
        .await
        .expect("load short page");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value = resp.json().await.expect("json");
    assert_eq!(body["video"]["video_type"], 1);
    assert_eq!(body["stats"]["video_count"], 2);
    assert_eq!(body["stats"]["total_duration_seconds"], 75);
    let queue = body["queue"].as_array().expect("queue");
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0]["video_id"], "short00223");
    assert_eq!(queue[0]["video_type"], 1);

    let resp = app
        .client
        .post(app.url("/api/watch_load_first_video"))
        .json(&serde_json::json!({ "filters": { "video_type": "short" } }))
        .send()
        .await
        .expect("load first short");
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.json::<String>().await.expect("id"), "short00123");

    let resp = app
        .client
        .post(app.url("/api/watch_load_page"))
        .json(&serde_json::json!({
            "video_id": "video00123",
            "filters": { "video_type": "all" }
        }))
        .send()
        .await
        .expect("load all page");
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value = resp.json().await.expect("json");
    assert_eq!(body["stats"]["video_count"], 4);
    assert_eq!(body["queue"].as_array().expect("queue").len(), 3);

    app.shutdown().await;
}
