-- Repair: re-sync cr-sqlite metadata for youtube_videos after schema changes
-- that were applied without crsql_begin_alter/crsql_commit_alter.
SELECT crsql_begin_alter('youtube_videos');
SELECT crsql_commit_alter('youtube_videos');
