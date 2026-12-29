CREATE TABLE youtube_likes (
  video_id TEXT PRIMARY KEY NOT NULL,
  liked_at INTEGER NOT NULL DEFAULT 0
);
SELECT crsql_as_crr('youtube_likes');
