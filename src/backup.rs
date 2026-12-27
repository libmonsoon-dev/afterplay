//! Daily full-database backups.
//!
//! One background job creates a single consistent SQLite snapshot per day at
//! [`BACKUP_TIME`] local time and keeps the [`MAX_BACKUPS`] most recent files.
//! If today's snapshot is missing when the job starts (e.g. after downtime), it
//! catches up immediately.

use std::ffi::{CStr, CString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::{Duration, UNIX_EPOCH};

use crate::dto::BackupInfo;
use chrono::{DateTime, Local, LocalResult, NaiveDate, NaiveTime, TimeZone};
use diesel::{QueryableByName, SqliteConnection, sql_query, sql_types};
use diesel_async::{AsyncConnection, RunQueryDsl, sync_connection_wrapper::SyncConnectionWrapper};
use futures_util::future::join_all;
use libsqlite3_sys as ffi;
use tokio_util::sync::CancellationToken;
use tracing::{error, info};

pub const BACKUP_TIME: NaiveTime = NaiveTime::from_hms_opt(3, 0, 0).expect("valid backup time");
pub const MAX_BACKUPS: usize = 7;

const FILE_PREFIX: &str = "afterplay-";
const FILE_SUFFIX: &str = ".sqlite";
const TMP_SUFFIX: &str = ".tmp";
const BUSY_TIMEOUT_MS: i32 = 5_000;
const BUSY_RETRY_LIMIT: usize = 250;
const BUSY_RETRY_DELAY: Duration = Duration::from_millis(20);
const BACKUP_STEP_PAGES: i32 = 64;

// libsqlite3-sys blocklists sqlite3_close_v2 in its bindings, but cr-sqlite can
// leave statements alive on a connection so plain sqlite3_close returns BUSY.
unsafe extern "C" {
    fn sqlite3_close_v2(db: *mut ffi::sqlite3) -> std::ffi::c_int;
}

#[derive(Debug, Clone)]
pub struct Config {
    pub db_path: PathBuf,
    pub backup_dir: PathBuf,
}

impl Config {
    pub fn new(db_path: PathBuf) -> Self {
        let backup_dir = db_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("backups");
        Self {
            db_path,
            backup_dir,
        }
    }
}

/// Runs the backup loop until `cancel` is triggered.
pub async fn run(cfg: Config, cancel: CancellationToken) {
    loop {
        if cancel.is_cancelled() {
            break;
        }

        let job = cfg.clone();
        let result = tokio::task::spawn_blocking(move || backup_if_needed(&job)).await;
        match result {
            Ok(Ok(true)) => {
                info!(dir = %cfg.backup_dir.display(), "created daily database backup");
            }
            Ok(Ok(false)) => {}
            Ok(Err(err)) => error!(?err, "database backup failed"),
            Err(err) => error!(?err, "database backup task failed"),
        }

        tokio::select! {
            _ = tokio::time::sleep(delay_until_next_run(Local::now())) => {},
            _ = cancel.cancelled() => break,
        }
    }
}

fn backup_if_needed(cfg: &Config) -> anyhow::Result<bool> {
    cleanup_tmp(&cfg.backup_dir)?;

    let today = Local::now().date_naive();
    if has_backup_for(&cfg.backup_dir, today)? {
        return Ok(false);
    }
    fs::create_dir_all(&cfg.backup_dir)?;

    let tmp_path = cfg.backup_dir.join(format!(
        ".{FILE_PREFIX}{}{TMP_SUFFIX}",
        today.format("%Y-%m-%d")
    ));
    let result = (|| -> anyhow::Result<()> {
        online_backup(&cfg.db_path, &tmp_path)?;
        fs::rename(&tmp_path, backup_path(&cfg.backup_dir, today))?;
        prune_backups(&cfg.backup_dir)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result.map(|()| true)
}

/// Copies every page of the live database into `dst_path` using SQLite's online
/// backup API, so all user tables, indexes and cr-sqlite shadow tables are
/// included in a single consistent file without enumerating tables.
fn online_backup(src_path: &Path, dst_path: &Path) -> anyhow::Result<()> {
    let src_c = path_to_cstring(src_path, "source database")?;
    let dst_c = path_to_cstring(dst_path, "backup file")?;

    // SAFETY: sqlite3 handles are checked after open and released with
    // sqlite3_close_v2 on every exit path (cr-sqlite keeps statements alive, so
    // plain sqlite3_close can return SQLITE_BUSY).
    unsafe {
        let mut src: *mut ffi::sqlite3 = ptr::null_mut();
        let rc = ffi::sqlite3_open_v2(
            src_c.as_ptr(),
            &mut src,
            ffi::SQLITE_OPEN_READONLY | ffi::SQLITE_OPEN_FULLMUTEX,
            ptr::null(),
        );
        anyhow::ensure!(
            rc == ffi::SQLITE_OK,
            "open source database {}: {}",
            src_path.display(),
            errmsg(src)
        );
        ffi::sqlite3_busy_timeout(src, BUSY_TIMEOUT_MS);

        let mut dst: *mut ffi::sqlite3 = ptr::null_mut();
        let rc = ffi::sqlite3_open_v2(
            dst_c.as_ptr(),
            &mut dst,
            ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE | ffi::SQLITE_OPEN_FULLMUTEX,
            ptr::null(),
        );
        if rc != ffi::SQLITE_OK {
            let msg = errmsg(dst);
            sqlite3_close_v2(src);
            sqlite3_close_v2(dst);
            anyhow::bail!("open backup file {}: {msg}", dst_path.display());
        }
        ffi::sqlite3_busy_timeout(dst, BUSY_TIMEOUT_MS);

        let result = backup_pages(src, dst);
        sqlite3_close_v2(dst);
        sqlite3_close_v2(src);
        result
    }
}

fn backup_pages(src: *mut ffi::sqlite3, dst: *mut ffi::sqlite3) -> anyhow::Result<()> {
    // SAFETY: both handles are open, non-null sqlite3 connections and c"main"
    // is a NUL-terminated schema name.
    let backup = unsafe { ffi::sqlite3_backup_init(dst, c"main".as_ptr(), src, c"main".as_ptr()) };
    if backup.is_null() {
        anyhow::bail!("initialize online backup: {}", unsafe { errmsg(dst) });
    }

    let mut retries = 0;
    let step_rc = loop {
        // SAFETY: `backup` is the live handle returned by sqlite3_backup_init.
        let rc = unsafe { ffi::sqlite3_backup_step(backup, BACKUP_STEP_PAGES) };
        match rc {
            ffi::SQLITE_OK | ffi::SQLITE_DONE => break rc,
            ffi::SQLITE_BUSY | ffi::SQLITE_LOCKED if retries < BUSY_RETRY_LIMIT => {
                retries += 1;
                std::thread::sleep(BUSY_RETRY_DELAY);
            }
            other => {
                // SAFETY: finish releases the backup object even on failure.
                unsafe { ffi::sqlite3_backup_finish(backup) };
                anyhow::bail!("copy database pages: sqlite error {other}");
            }
        }
    };
    // SAFETY: finish releases the backup object and is called exactly once.
    let finish_rc = unsafe { ffi::sqlite3_backup_finish(backup) };
    if finish_rc != ffi::SQLITE_OK {
        anyhow::bail!("finish online backup: {}", unsafe { errmsg(dst) });
    }
    anyhow::ensure!(step_rc == ffi::SQLITE_DONE, "online backup did not finish");
    Ok(())
}

fn path_to_cstring(path: &Path, what: &str) -> anyhow::Result<CString> {
    let value = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("{what} path is not valid UTF-8"))?;
    Ok(CString::new(value)?)
}

/// SAFETY: `db` must be a valid sqlite3 connection handle.
unsafe fn errmsg(db: *mut ffi::sqlite3) -> String {
    if db.is_null() {
        return "out of memory".to_string();
    }
    // SAFETY: sqlite3_errmsg returns a NUL-terminated string owned by SQLite.
    let ptr = unsafe { ffi::sqlite3_errmsg(db) };
    if ptr.is_null() {
        "unknown sqlite error".to_string()
    } else {
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }
}

fn delay_until_next_run(now: DateTime<Local>) -> Duration {
    let today = now.date_naive();
    let tomorrow = today.succ_opt().unwrap_or(today);
    [today, tomorrow]
        .into_iter()
        .filter_map(
            |date| match Local.from_local_datetime(&date.and_time(BACKUP_TIME)) {
                LocalResult::Single(dt) | LocalResult::Ambiguous(dt, _) => Some(dt),
                LocalResult::None => None,
            },
        )
        .find(|&candidate| candidate > now)
        .and_then(|candidate| (candidate - now).to_std().ok())
        .unwrap_or(Duration::from_secs(3600))
}

fn backup_path(dir: &Path, date: NaiveDate) -> PathBuf {
    dir.join(format!(
        "{FILE_PREFIX}{}{FILE_SUFFIX}",
        date.format("%Y-%m-%d")
    ))
}

fn parse_backup_date(name: &str) -> Option<NaiveDate> {
    let date = name.strip_prefix(FILE_PREFIX)?.strip_suffix(FILE_SUFFIX)?;
    NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()
}

fn list_backups(dir: &Path) -> io::Result<Vec<(NaiveDate, PathBuf)>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut backups = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Some(date) = parse_backup_date(name) {
            backups.push((date, entry.path()));
        }
    }
    backups.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    Ok(backups)
}

#[derive(QueryableByName)]
struct VideoCountRow {
    #[diesel(sql_type = sql_types::BigInt)]
    count: i64,
}

/// Counts live `youtube_videos` rows inside a backup file using the async
/// Diesel driver. Any failure is reported as `0` so one unreadable backup does
/// not hide the rest of the status table.
async fn count_videos(path: &Path) -> u64 {
    let result: anyhow::Result<u64> = async {
        // Diesel's SQLite raw connection opens with SQLITE_OPEN_URI; `mode=ro`
        // keeps backup files untouched (no journal/WAL or mtime changes).
        let mut url = url::Url::from_file_path(path)
            .map_err(|_| anyhow::anyhow!("backup path is not absolute"))?;
        url.set_query(Some("mode=ro"));

        let mut conn = SyncConnectionWrapper::<SqliteConnection>::establish(url.as_str()).await?;
        let row: VideoCountRow = RunQueryDsl::get_result(
            sql_query("SELECT COUNT(*) AS count FROM youtube_videos"),
            &mut conn,
        )
        .await?;

        // cr-sqlite is auto-loaded on every connection and keeps prepared
        // statements alive, so Diesel's sqlite3_close panics unless finalized.
        // If finalize fails, leak the connection instead of panicking on drop.
        if RunQueryDsl::execute(sql_query("SELECT crsql_finalize()"), &mut conn)
            .await
            .is_err()
        {
            std::mem::forget(conn);
            anyhow::bail!("failed to finalize cr-sqlite on backup");
        }
        Ok(row.count.max(0) as u64)
    }
    .await;

    match result {
        Ok(count) => count,
        Err(err) => {
            tracing::warn!(?err, path = %path.display(), "failed to count youtube_videos in backup");
            0
        }
    }
}

/// Lists existing backups newest first, with completion time, size, and the
/// number of `youtube_videos` rows for the status page. Time comes from file
/// metadata because backup filenames carry only the date.
pub async fn list(cfg: &Config) -> io::Result<Vec<BackupInfo>> {
    let futures = list_backups(&cfg.backup_dir)?
        .into_iter()
        .map(|(_, path)| async move {
            let meta = fs::metadata(&path)?;
            let modified_at = meta
                .modified()?
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            let video_count = count_videos(&path).await;
            Ok::<_, io::Error>(BackupInfo {
                modified_at,
                time_label: crate::dto::format_local_timestamp(modified_at),
                size_bytes: meta.len(),
                video_count,
            })
        });
    join_all(futures).await.into_iter().collect()
}

fn has_backup_for(dir: &Path, date: NaiveDate) -> io::Result<bool> {
    Ok(list_backups(dir)?.iter().any(|(d, _)| *d == date))
}

fn prune_backups(dir: &Path) -> anyhow::Result<()> {
    for (_, path) in list_backups(dir)?.into_iter().skip(MAX_BACKUPS) {
        fs::remove_file(&path)?;
    }
    Ok(())
}

fn cleanup_tmp(dir: &Path) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.file_name().to_string_lossy().ends_with(TMP_SUFFIX)
        {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("afterplay-backup-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn touch(path: &Path) {
        fs::write(path, b"backup").expect("create backup file");
    }

    #[test]
    fn parses_only_dated_backup_names() {
        assert_eq!(
            parse_backup_date("afterplay-2026-12-23.sqlite"),
            NaiveDate::from_ymd_opt(2026, 12, 23)
        );
        assert_eq!(parse_backup_date("afterplay-2026-13-23.sqlite"), None);
        assert_eq!(parse_backup_date(".afterplay-2026-12-23.sqlite.tmp"), None);
        assert_eq!(parse_backup_date("other-2026-12-23.sqlite"), None);
    }

    #[test]
    fn detects_existing_backup_for_date() {
        let dir = temp_dir();
        let date = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        assert!(!has_backup_for(&dir, date).unwrap());
        touch(&backup_path(&dir, date));
        assert!(has_backup_for(&dir, date).unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prunes_to_seven_newest_backups() {
        let dir = temp_dir();
        let start = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        for day in 0..10 {
            let date = start + chrono::Duration::days(day);
            touch(&backup_path(&dir, date));
        }
        touch(&dir.join(".afterplay-2026-12-19.sqlite.tmp"));

        prune_backups(&dir).unwrap();
        cleanup_tmp(&dir).unwrap();

        let kept: Vec<NaiveDate> = list_backups(&dir)
            .unwrap()
            .into_iter()
            .map(|(date, _)| date)
            .collect();
        let expected: Vec<NaiveDate> = (3..10)
            .rev()
            .map(|day| start + chrono::Duration::days(day))
            .collect();
        assert_eq!(kept, expected);
        assert!(!dir.join(".afterplay-2026-12-19.sqlite.tmp").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn lists_backups_newest_first_with_size_and_modified_time() {
        let dir = temp_dir();
        let cfg = Config {
            db_path: dir.join("afterplay.sqlite"),
            backup_dir: dir.clone(),
        };
        assert!(list(&cfg).await.unwrap().is_empty());

        let start = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        for day in 0..3 {
            let path = backup_path(&dir, start + chrono::Duration::days(day));
            fs::write(&path, vec![b'x'; (day as usize + 1) * 10]).unwrap();
            let modified = UNIX_EPOCH + Duration::from_secs(1_700_000_000 + day as u64 * 3600);
            fs::File::open(&path)
                .unwrap()
                .set_modified(modified)
                .unwrap();
        }
        fs::write(dir.join(".afterplay-2026-12-23.sqlite.tmp"), b"tmp").unwrap();

        let rows = list(&cfg).await.unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| row.video_count == 0));
        assert_eq!(
            rows.iter().map(|row| row.size_bytes).collect::<Vec<_>>(),
            vec![30, 20, 10]
        );
        assert_eq!(
            rows.iter().map(|row| row.modified_at).collect::<Vec<_>>(),
            vec![1_700_000_000 + 7200, 1_700_000_000 + 3600, 1_700_000_000]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn config_places_backups_next_to_database() {
        let cfg = Config::new(PathBuf::from("/data/afterplay/afterplay.sqlite"));
        assert_eq!(cfg.backup_dir, PathBuf::from("/data/afterplay/backups"));
    }

    #[test]
    fn schedules_next_local_three_am() {
        let date = NaiveDate::from_ymd_opt(2026, 6, 15).unwrap();
        let before = Local
            .from_local_datetime(&date.and_hms_opt(2, 59, 0).unwrap())
            .unwrap();
        assert_eq!(delay_until_next_run(before), Duration::from_secs(60));

        let at = Local
            .from_local_datetime(&date.and_hms_opt(3, 0, 0).unwrap())
            .unwrap();
        assert_eq!(delay_until_next_run(at), Duration::from_secs(86_400));

        let after = Local
            .from_local_datetime(&date.and_hms_opt(3, 0, 1).unwrap())
            .unwrap();
        assert_eq!(delay_until_next_run(after), Duration::from_secs(86_399));
    }
}
