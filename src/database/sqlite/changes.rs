//! Helpers for cr-sqlite change tracking.
//!
//! Values flowing through `crsql_changes` are dynamically typed, so SQLite's
//! `typeof()` is used to preserve the original storage class alongside the value.

use diesel::SqliteConnection;
use diesel::sql_types;
use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl as _;
use diesel_async::sync_connection_wrapper::SyncConnectionWrapper;

use crate::sync::protocol::{Change, SyncValue};

#[derive(QueryableByName)]
struct SiteIdRow {
    #[diesel(sql_type = sql_types::Binary)]
    site_id: Vec<u8>,
}

#[derive(QueryableByName)]
struct DbVersionRow {
    #[diesel(sql_type = sql_types::BigInt)]
    db_version: i64,
}

#[derive(QueryableByName)]
struct ChangeRow {
    #[diesel(column_name = table_name, sql_type = sql_types::Text)]
    table_name: String,
    #[diesel(sql_type = sql_types::Binary)]
    pk: Vec<u8>,
    #[diesel(sql_type = sql_types::Text)]
    cid: String,
    #[diesel(sql_type = sql_types::BigInt)]
    col_version: i64,
    #[diesel(sql_type = sql_types::BigInt)]
    db_version: i64,
    #[diesel(sql_type = sql_types::Binary)]
    site_id: Vec<u8>,
    #[diesel(sql_type = sql_types::BigInt)]
    cl: i64,
    #[diesel(sql_type = sql_types::BigInt)]
    seq: i64,
    #[diesel(sql_type = sql_types::Text)]
    val_type: String,
    #[diesel(sql_type = sql_types::Nullable<sql_types::Text>)]
    val_text: Option<String>,
    #[diesel(sql_type = sql_types::Nullable<sql_types::Binary>)]
    val_blob: Option<Vec<u8>>,
    #[diesel(sql_type = sql_types::Nullable<sql_types::Double>)]
    val_real: Option<f64>,
    #[diesel(sql_type = sql_types::Nullable<sql_types::BigInt>)]
    val_int: Option<i64>,
}

impl ChangeRow {
    fn into_change(self) -> Change {
        let val = match self.val_type.as_str() {
            "blob" => SyncValue::Blob(self.val_blob.unwrap_or_default()),
            "integer" => SyncValue::Integer(self.val_int.unwrap_or_default()),
            "real" => SyncValue::Real(self.val_real.unwrap_or_default()),
            "null" => SyncValue::Null,
            _ => SyncValue::Text(self.val_text.unwrap_or_default()),
        };

        Change {
            table: self.table_name,
            pk: self.pk,
            cid: self.cid,
            val,
            col_version: self.col_version,
            db_version: self.db_version,
            site_id: self.site_id,
            cl: self.cl,
            seq: self.seq,
        }
    }
}

async fn apply_one(
    conn: &mut SyncConnectionWrapper<SqliteConnection>,
    change: &Change,
) -> anyhow::Result<()> {
    // The storage class is picked from a fixed whitelist, never from peer data,
    // so the `CAST` target below cannot be used for SQL injection. The value
    // itself is always bound as a parameter.
    let (cast, value): (&str, Option<Vec<u8>>) = match &change.val {
        SyncValue::Blob(bytes) => ("BLOB", Some(bytes.clone())),
        SyncValue::Text(text) => ("TEXT", Some(text.as_bytes().to_vec())),
        SyncValue::Integer(number) => ("INTEGER", Some(number.to_string().into_bytes())),
        SyncValue::Real(number) => ("REAL", Some(number.to_string().into_bytes())),
        SyncValue::Null => ("BLOB", None),
    };

    let sql = format!(
        r#"INSERT INTO crsql_changes ("table", pk, cid, val, col_version, db_version, site_id, cl, seq)
           VALUES (?, ?, ?, CAST(? AS {cast}), ?, ?, ?, ?, ?)"#
    );

    diesel_async::RunQueryDsl::execute(
        sql_query(sql)
            .bind::<sql_types::Text, _>(&change.table)
            .bind::<sql_types::Binary, _>(&change.pk)
            .bind::<sql_types::Text, _>(&change.cid)
            .bind::<sql_types::Nullable<sql_types::Binary>, _>(value)
            .bind::<sql_types::BigInt, _>(change.col_version)
            .bind::<sql_types::BigInt, _>(change.db_version)
            .bind::<sql_types::Binary, _>(&change.site_id)
            .bind::<sql_types::BigInt, _>(change.cl)
            .bind::<sql_types::BigInt, _>(change.seq),
        conn,
    )
    .await?;

    Ok(())
}

pub async fn site_id(
    conn: &mut SyncConnectionWrapper<SqliteConnection>,
) -> anyhow::Result<Vec<u8>> {
    let row: SiteIdRow =
        diesel_async::RunQueryDsl::get_result(sql_query("SELECT crsql_site_id() AS site_id"), conn)
            .await?;
    Ok(row.site_id)
}

pub async fn db_version(conn: &mut SyncConnectionWrapper<SqliteConnection>) -> anyhow::Result<i64> {
    let row: DbVersionRow = diesel_async::RunQueryDsl::get_result(
        sql_query("SELECT crsql_db_version() AS db_version"),
        conn,
    )
    .await?;
    Ok(row.db_version)
}

pub async fn changes_since(
    conn: &mut SyncConnectionWrapper<SqliteConnection>,
    since: i64,
    exclude_site: &[u8],
) -> anyhow::Result<Vec<Change>> {
    let sql = r#"SELECT "table" AS table_name, pk, cid, col_version, db_version, site_id, cl, seq, typeof(val) AS val_type,
                  CASE typeof(val) WHEN 'blob' THEN NULL ELSE CAST(val AS TEXT) END AS val_text,
                  CASE typeof(val) WHEN 'blob' THEN val ELSE NULL END AS val_blob,
                  CASE typeof(val) WHEN 'real' THEN val ELSE NULL END AS val_real,
                  CASE typeof(val) WHEN 'integer' THEN val ELSE NULL END AS val_int
           FROM crsql_changes
           WHERE db_version > ? AND site_id IS NOT ?
           ORDER BY db_version ASC, seq ASC"#;

    let rows: Vec<ChangeRow> = diesel_async::RunQueryDsl::load(
        sql_query(sql)
            .bind::<sql_types::BigInt, _>(since)
            .bind::<sql_types::Binary, _>(exclude_site),
        conn,
    )
    .await?;
    Ok(rows.into_iter().map(ChangeRow::into_change).collect())
}

pub async fn apply_changes(
    conn: &mut SyncConnectionWrapper<SqliteConnection>,
    changes: &[Change],
) -> anyhow::Result<usize> {
    diesel_async::RunQueryDsl::execute(sql_query("BEGIN IMMEDIATE"), conn).await?;
    let result = async {
        let mut applied = 0usize;
        for change in changes {
            apply_one(conn, change).await?;
            applied += 1;
        }
        Ok::<usize, anyhow::Error>(applied)
    }
    .await;
    match result {
        Ok(applied) => {
            diesel_async::RunQueryDsl::execute(sql_query("COMMIT"), conn).await?;
            Ok(applied)
        }
        Err(err) => {
            let _ = diesel_async::RunQueryDsl::execute(sql_query("ROLLBACK"), conn).await;
            Err(err)
        }
    }
}

pub async fn finalize(conn: &mut SyncConnectionWrapper<SqliteConnection>) -> anyhow::Result<()> {
    diesel_async::RunQueryDsl::execute(sql_query("SELECT crsql_finalize()"), conn).await?;
    Ok(())
}
