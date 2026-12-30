SELECT crsql_begin_alter('youtube_videos');
ALTER TABLE youtube_videos ADD COLUMN video_type INTEGER NOT NULL DEFAULT 0;
SELECT crsql_commit_alter('youtube_videos');
