CREATE TABLE youtube_videos (
  video_id TEXT PRIMARY KEY NOT NULL,
  channel_id TEXT NOT NULL DEFAULT '',
  title TEXT NOT NULL DEFAULT '',
  thumbnail_url TEXT,
  published_at INTEGER,
  seen_at INTEGER,
  fetched_at INTEGER NOT NULL DEFAULT (strftime('%s','now')),
  created_at INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);
CREATE INDEX IF NOT EXISTS idx_youtube_videos_published_at ON youtube_videos(published_at DESC);
SELECT crsql_as_crr('youtube_videos');
