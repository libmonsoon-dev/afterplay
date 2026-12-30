SELECT crsql_begin_alter('youtube_videos');
ALTER TABLE youtube_videos DROP COLUMN video_type;
SELECT crsql_commit_alter('youtube_videos');
