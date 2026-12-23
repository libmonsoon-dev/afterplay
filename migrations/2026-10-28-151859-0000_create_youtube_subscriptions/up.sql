CREATE TABLE youtube_subscriptions (
  channel_id TEXT PRIMARY KEY NOT NULL,
  created_at INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);
SELECT crsql_as_crr('youtube_subscriptions');
