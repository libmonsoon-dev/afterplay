CREATE TABLE youtube_channels (
  channel_id TEXT PRIMARY KEY NOT NULL,
  title TEXT,
  thumbnail_url TEXT,
  uploads_playlist_id TEXT,
  created_at INTEGER NOT NULL DEFAULT (strftime('%s','now')),
  updated_at INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);
SELECT crsql_as_crr('youtube_channels');
