//! The event file: one SQLite database per event (R-ISO-1, R-NF-4).
//!
//! A [`Store`] holds the open file and the [`Book`]. Each command is applied to a copy of the
//! book first; the difference is then written in one SQL transaction together with its change
//! log entries and read back; only after the commit does the copy become the book. A failed
//! command leaves both the file and the book as they were. See `docs/technical-design.md` §6.

mod backup;
mod codec;
pub(crate) mod read;
mod write;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::{Connection, ErrorCode, OpenFlags, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use time::{Date, OffsetDateTime};
use ts_rs::TS;

pub use backup::{BackupPolicy, list as list_backups, taken_at as backup_time};

use crate::book::{Book, Saved};
use crate::entry::TxnDraft;
use crate::error::DomainError;
use crate::integrity::{self, Report};
use crate::model::{AccountDraft, AttachmentId, BlockerOverride, EventDetails, ImportId, TxnId};
use crate::tickets::TicketBatch;
use crate::{APPLICATION_ID, SCHEMA_VERSION};

/// Migrations, in order. Migration `n` (1-based) brings a file to schema version `n`. Released
/// ones are never edited (`tests/sample_file.rs`).
const MIGRATIONS: &[&str] = &[
    include_str!("../../migrations/0001_initial.sql"),
    include_str!("../../migrations/0002_payment_methods.sql"),
    include_str!("../../migrations/0003_ticket_fees_estimate.sql"),
    include_str!("../../migrations/0004_suppliers.sql"),
];

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(transparent)]
    Domain(#[from] DomainError),
    #[error("this file is not a Lancelot event file")]
    NotAnEventFile,
    #[error(
        "this event file needs a newer Lancelot (schema {found}, this version reads up to {supported})"
    )]
    NewerSchema { found: u32, supported: u32 },
    #[error("this event file is already open")]
    AlreadyOpen,
    #[error("a file with this name already exists")]
    AlreadyExists,
    #[error("the event file is damaged and cannot be opened")]
    Damaged(Report),
    #[error("the change was not saved because the integrity check failed")]
    IntegrityFailed(Report),
    #[error("the event file is damaged: {0}")]
    Corrupt(String),
    #[error("this event file is intact, but what it holds does not fit together")]
    Inconsistent(Report),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl StoreError {
    pub(crate) fn corrupt(reason: impl Into<String>) -> StoreError {
        StoreError::Corrupt(reason.into())
    }

    /// Stable identifier for the UI.
    pub fn code(&self) -> &'static str {
        match self {
            StoreError::Domain(e) => e.code(),
            StoreError::NotAnEventFile => "not_an_event_file",
            StoreError::NewerSchema { .. } => "newer_schema",
            StoreError::AlreadyOpen => "already_open",
            StoreError::AlreadyExists => "already_exists",
            StoreError::Damaged(_) => "damaged",
            StoreError::IntegrityFailed(_) => "integrity_failed",
            StoreError::Corrupt(_) => "corrupt",
            StoreError::Inconsistent(_) => "inconsistent",
            StoreError::Sqlite(_) => "sqlite",
            StoreError::Json(_) => "json",
            StoreError::Io(_) => "io",
        }
    }
}

/// Where "now" comes from. Tests pass a clock they control.
pub type Clock = Arc<dyn Fn() -> OffsetDateTime + Send + Sync>;

#[derive(Clone)]
pub struct StoreOptions {
    pub backups: Option<BackupPolicy>,
    pub clock: Clock,
}

impl Default for StoreOptions {
    fn default() -> StoreOptions {
        StoreOptions {
            backups: None,
            clock: Arc::new(OffsetDateTime::now_utc),
        }
    }
}

/// One entry of the change log (R-TX-6).
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ChangeLogEntry {
    #[ts(type = "number")]
    pub id: i64,
    pub at: String,
    pub entity: String,
    #[ts(type = "number")]
    pub entity_id: i64,
    pub op: String,
    pub before: Option<serde_json::Value>,
    pub after: Option<serde_json::Value>,
}

pub struct Store {
    conn: Connection,
    path: PathBuf,
    uuid: String,
    book: Book,
    options: StoreOptions,
    last_backup: Option<OffsetDateTime>,
    backup_error: Option<String>,
}

impl Store {
    /// Creates a new event file and opens it. Never overwrites an existing file.
    ///
    /// The file is written next to its target under a temporary name and linked into place,
    /// so a crash never leaves a half-written event file behind.
    pub fn create(
        path: &Path,
        details: EventDetails,
        accounts: &[AccountDraft],
        options: StoreOptions,
    ) -> Result<(Store, Report), StoreError> {
        Store::create_with(path, Book::new(details, accounts)?, options)
    }

    /// Creates a new event file from a template (R-EVT-3).
    pub fn create_from_template(
        path: &Path,
        details: EventDetails,
        template: &Book,
        options: StoreOptions,
    ) -> Result<(Store, Report), StoreError> {
        Store::create_with(path, Book::from_template(template, details)?, options)
    }

    fn create_with(
        path: &Path,
        book: Book,
        options: StoreOptions,
    ) -> Result<(Store, Report), StoreError> {
        if path.exists() {
            return Err(StoreError::AlreadyExists);
        }
        let uuid = uuid::Uuid::new_v4().hyphenated().to_string();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("event");
        let tmp = path.with_file_name(format!(".{name}.{uuid}.tmp"));

        let written = (|| -> Result<(), StoreError> {
            let mut conn = Connection::open(&tmp)?;
            configure(&conn)?;
            conn.pragma_update(None, "application_id", i64::from(APPLICATION_ID))?;
            migrate(&mut conn, 0)?;
            let now = (options.clock)();
            let tx = conn.transaction()?;
            for (key, value) in [
                ("event_uuid", uuid.clone()),
                ("created_at", codec::timestamp_text(now)?),
                ("created_by", format!("Lancelot {}", crate::VERSION)),
            ] {
                tx.execute(
                    "INSERT INTO meta (key, value) VALUES (?1, ?2)",
                    params![key, value],
                )?;
            }
            write::persist(&tx, None, &book, &BTreeMap::new(), now)?;
            tx.commit()?;
            conn.close().map_err(|(_, e)| e)?;
            Ok(())
        })();
        let placed = written.and_then(|()| place(&tmp, path));
        let _ = std::fs::remove_file(&tmp);
        placed?;
        Store::open(path, options)
    }

    /// Opens an event file: checks that it is one, takes the single-writer lock, migrates it if
    /// needed, runs the full integrity check, loads the book and backs it up.
    ///
    /// A file that cannot be loaded is reported as [`StoreError::Damaged`]. A file that loads
    /// but has issues opens, and the issues are in the returned report (R-COR-5).
    pub fn open(path: &Path, options: StoreOptions) -> Result<(Store, Report), StoreError> {
        check_header(path)?;
        let mut conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(std::time::Duration::ZERO)?;
        // Take the single-writer lock before anything else touches the file. In exclusive
        // locking mode it is held until the connection closes.
        let locked =
            conn.execute_batch("PRAGMA locking_mode = EXCLUSIVE; BEGIN IMMEDIATE; COMMIT;");
        if let Err(e) = locked {
            return Err(match e.sqlite_error_code() {
                Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => {
                    StoreError::AlreadyOpen
                }
                _ => e.into(),
            });
        }
        configure(&conn)?;

        let app_id: i64 = conn.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if app_id != i64::from(APPLICATION_ID) || version == 0 {
            return Err(StoreError::NotAnEventFile);
        }
        if version > SCHEMA_VERSION {
            return Err(StoreError::NewerSchema {
                found: version,
                supported: SCHEMA_VERSION,
            });
        }
        let uuid = read::event_uuid(&conn)?;

        // Back up before migrating, so the original survives a failed migration. A file of the
        // current version is checked first instead: a damaged file is never backed up, so
        // retrying it can never push the good backups out.
        let now = (options.clock)();
        let mut last_backup = None;
        let mut backup = |conn: &Connection| -> Result<(), StoreError> {
            if let Some(policy) = &options.backups {
                backup::write(conn, policy, &uuid, now)?;
                last_backup = Some(now);
            }
            Ok(())
        };
        if version < SCHEMA_VERSION {
            backup(&conn)?;
            migrate(&mut conn, version)?;
        }

        let (mut report, loaded) = integrity::inspect(&conn)?;
        let (stored, book) = match loaded {
            Ok(loaded) => loaded,
            Err(reason) => return Err(unloadable(report, reason)),
        };
        if version == SCHEMA_VERSION {
            backup(&conn)?;
        }
        // The tickets are the source of truth: bring the generated entries in line with them, with
        // the backup above taken first. A changed wording is not worth a word; changed money is.
        let (changed, moved) = book.regenerated(&stored);
        if changed {
            let tx = conn.transaction()?;
            write::persist(&tx, Some(&stored), &book, &BTreeMap::new(), now)?;
            read_back(&tx, &book)?;
            tx.commit()?;
        }
        if moved > 0 {
            report.warning(
                "ticket_income_regenerated",
                format!(
                    "{moved} ticket {} did not match the tickets and were recalculated",
                    if moved == 1 { "entry" } else { "entries" }
                ),
            );
        }
        let store = Store {
            conn,
            path: path.to_owned(),
            uuid,
            book,
            options,
            last_backup,
            backup_error: None,
        };
        Ok((store, report))
    }

    // --- reading -------------------------------------------------------------------------

    pub fn book(&self) -> &Book {
        &self.book
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The event's UUID, which names its backup folder.
    pub fn event_uuid(&self) -> &str {
        &self.uuid
    }

    /// The bytes of an attachment.
    pub fn attachment_data(&self, id: AttachmentId) -> Result<Vec<u8>, StoreError> {
        use rusqlite::OptionalExtension;
        self.conn
            .query_row("SELECT data FROM attachment WHERE id = ?1", [id.0], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or(StoreError::Domain(DomainError::UnknownAttachment))
    }

    /// The newest `limit` change log entries, newest first.
    pub fn change_log(&self, limit: usize) -> Result<Vec<ChangeLogEntry>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, at, entity, entity_id, op, before, after FROM change_log ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })?;
        let json = |s: Option<String>| s.map(|s| serde_json::from_str(&s)).transpose();
        let mut out = Vec::new();
        for row in rows {
            let (id, at, entity, entity_id, op, before, after) = row?;
            out.push(ChangeLogEntry {
                id,
                at,
                entity,
                entity_id,
                op,
                before: json(before)?,
                after: json(after)?,
            });
        }
        Ok(out)
    }

    /// The full integrity check, including attachment hashes.
    pub fn check_integrity(&self) -> Result<Report, StoreError> {
        integrity::check(&self.conn)
    }

    /// The last backup failure after a change, if any. A failed backup never fails the change
    /// itself, which is already saved, but the app should show it.
    pub fn backup_error(&self) -> Option<&str> {
        self.backup_error.as_deref()
    }

    /// Changes where and how backups are written, e.g. after the backup count setting changed.
    pub fn set_backup_policy(&mut self, policy: Option<BackupPolicy>) {
        self.options.backups = policy;
    }

    /// Writes a backup now, regardless of the interval.
    pub fn backup_now(&mut self) -> Result<PathBuf, StoreError> {
        let policy = self
            .options
            .backups
            .clone()
            .ok_or_else(|| StoreError::corrupt("no backup folder configured"))?;
        let now = (self.options.clock)();
        let path = backup::write(&self.conn, &policy, &self.uuid, now)?;
        self.last_backup = Some(now);
        Ok(path)
    }

    // --- commands ------------------------------------------------------------------------

    /// Imports a batch of tickets as the snapshot of `date`.
    pub fn import_tickets(
        &mut self,
        batch: &TicketBatch,
        date: Date,
    ) -> Result<ImportId, StoreError> {
        let now = (self.options.clock)();
        self.change(|b| b.import_tickets(batch, date, now))
    }

    /// Closes the event (R-SET-7). Closing and reopening are in the change log.
    pub fn close(&mut self, overrides: Vec<BlockerOverride>) -> Result<(), StoreError> {
        let now = (self.options.clock)();
        self.change(|b| b.close(overrides, now))
    }

    /// Stores a file inside the event file (R-ATT-1, R-ATT-2).
    pub fn add_attachment(
        &mut self,
        txn: TxnId,
        filename: &str,
        data: &[u8],
    ) -> Result<AttachmentId, StoreError> {
        let now = (self.options.clock)();
        let file = NewFile::new(filename, data, now);
        let blobs = BTreeMap::from([(AttachmentId(self.book.next_ids().attachment), data)]);
        self.apply(&blobs, |b| file.add_to(b, txn))
    }

    /// Saves a transaction together with its new files and the attachments to remove, in one
    /// SQL transaction: a failed save never leaves a receipt without its transaction or the
    /// other way round.
    pub fn save_txn_with_files(
        &mut self,
        draft: &TxnDraft,
        id: Option<TxnId>,
        files: &[(String, Vec<u8>)],
        remove: &[AttachmentId],
    ) -> Result<Saved, StoreError> {
        let now = (self.options.clock)();
        let first = self.book.next_ids().attachment;
        let blobs: BTreeMap<AttachmentId, &[u8]> = files
            .iter()
            .enumerate()
            .map(|(i, (_, data))| (AttachmentId(first + i as i64), data.as_slice()))
            .collect();
        let new: Vec<NewFile> = files
            .iter()
            .map(|(name, data)| NewFile::new(name, data, now))
            .collect();
        self.apply(&blobs, |b| {
            if let Some(txn) = id {
                for a in remove {
                    if b.attachment(*a).map(|x| x.txn) != Some(txn) {
                        return Err(DomainError::UnknownAttachment);
                    }
                }
            }
            let saved = b.save_txn(draft, id)?;
            for a in remove {
                b.remove_attachment(*a)?;
            }
            for file in &new {
                file.add_to(b, saved.id)?;
            }
            Ok(saved)
        })
    }

    /// Applies a command to a copy of the book, writes the difference and reads it back in one
    /// SQL transaction, and keeps the copy only after the commit.
    pub fn change<T>(
        &mut self,
        command: impl FnOnce(&mut Book) -> Result<T, DomainError>,
    ) -> Result<T, StoreError> {
        self.apply(&BTreeMap::new(), command)
    }

    /// [`Store::change`] for a command that adds attachments, with their bytes by new id.
    fn apply<T>(
        &mut self,
        blobs: &BTreeMap<AttachmentId, &[u8]>,
        command: impl FnOnce(&mut Book) -> Result<T, DomainError>,
    ) -> Result<T, StoreError> {
        let mut next = self.book.clone();
        let value = command(&mut next)?;
        if next == self.book {
            return Ok(value);
        }
        let now = (self.options.clock)();
        let tx = self.conn.transaction()?;
        write::persist(&tx, Some(&self.book), &next, blobs, now)?;
        read_back(&tx, &next)?;
        tx.commit()?;
        self.book = next;
        self.backup_after_change(now);
        Ok(value)
    }

    fn backup_after_change(&mut self, now: OffsetDateTime) {
        let Some(policy) = &self.options.backups else {
            return;
        };
        if self
            .last_backup
            .is_some_and(|last| now - last < policy.interval)
        {
            return;
        }
        match backup::write(&self.conn, policy, &self.uuid, now) {
            Ok(_) => {
                self.last_backup = Some(now);
                self.backup_error = None;
            }
            Err(e) => self.backup_error = Some(e.to_string()),
        }
    }
}

/// Reads the UUID of an event file without opening it as a store, e.g. to list the backups of a
/// file that is damaged. Fails while another store holds the file open.
/// Reads another event file without changing it or taking its lock (R-ISO-4). A file open
/// elsewhere holds its lock and is refused as [`StoreError::AlreadyOpen`]. An older file is
/// migrated in a temporary copy, never in place.
pub fn read_book(path: &Path) -> Result<Book, StoreError> {
    check_header(path)?;
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::ZERO)?;
    let busy = |e: rusqlite::Error| match e.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => StoreError::AlreadyOpen,
        _ => e.into(),
    };
    let app_id: i64 = conn
        .pragma_query_value(None, "application_id", |r| r.get(0))
        .map_err(busy)?;
    let version: u32 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(busy)?;
    if app_id != i64::from(APPLICATION_ID) || version == 0 {
        return Err(StoreError::NotAnEventFile);
    }
    if version > SCHEMA_VERSION {
        return Err(StoreError::NewerSchema {
            found: version,
            supported: SCHEMA_VERSION,
        });
    }
    if version < SCHEMA_VERSION {
        return read_migrated_copy(&conn, version).map_err(|e| match e {
            StoreError::Sqlite(inner) => busy(inner),
            e => e,
        });
    }
    read_parts(&conn)
}

fn read_parts(conn: &Connection) -> Result<Book, StoreError> {
    let parts = read::parts(conn);
    match parts
        .map_err(|e| e.to_string())
        .and_then(|p| Book::from_parts(p).map_err(|e| e.to_string()))
    {
        Ok(book) => Ok(book),
        Err(reason) => Err(unloadable(integrity::check(conn)?, reason)),
    }
}

/// Copies an older file to a temporary one, migrates that and reads it.
fn read_migrated_copy(conn: &Connection, version: u32) -> Result<Book, StoreError> {
    let tmp = std::env::temp_dir().join(format!(
        "lancelot-read-{}.lancelot",
        uuid::Uuid::new_v4().hyphenated()
    ));
    let target = tmp
        .to_str()
        .ok_or_else(|| StoreError::corrupt("temporary path is not valid UTF-8"))?
        .to_owned();
    let read = (|| -> Result<Book, StoreError> {
        conn.execute("VACUUM INTO ?1", [&target])?;
        let mut copy = Connection::open(&tmp)?;
        configure(&copy)?;
        migrate(&mut copy, version)?;
        let book = read_parts(&copy);
        copy.close().map_err(|(_, e)| e)?;
        book
    })();
    let _ = std::fs::remove_file(&tmp);
    read
}

/// Confirms that the file now holds exactly `book`, before the write is committed. The generated
/// entries are compared as stored too, since loading regenerates them. Foreign keys are enforced
/// by the commit itself.
fn read_back(conn: &Connection, book: &Book) -> Result<(), StoreError> {
    let failed = |detail: String| {
        let mut report = Report::default();
        report.error("round_trip", detail);
        StoreError::IntegrityFailed(report)
    };
    let (stored, loaded) = read::parts(conn)
        .and_then(|p| Book::load(p).map_err(StoreError::from))
        .map_err(|e| failed(format!("the file does not load after this change: {e}")))?;
    if loaded != *book || loaded.regenerated(&stored).0 {
        return Err(failed("the file does not hold what was written".into()));
    }
    Ok(())
}

/// Why a file does not load: physical damage, or an intact file whose contents fail the rules.
fn unloadable(report: Report, reason: String) -> StoreError {
    if report.is_damaged() {
        StoreError::Damaged(report)
    } else if report.has_errors() {
        StoreError::Inconsistent(report)
    } else {
        StoreError::corrupt(reason)
    }
}

pub fn event_uuid_of(path: &Path) -> Result<String, StoreError> {
    check_header(path)?;
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let app_id: i64 = conn.pragma_query_value(None, "application_id", |r| r.get(0))?;
    if app_id != i64::from(APPLICATION_ID) {
        return Err(StoreError::NotAnEventFile);
    }
    read::event_uuid(&conn)
}

fn configure(conn: &Connection) -> Result<(), StoreError> {
    // DELETE journal: no -wal/-shm files next to the event file. FULL: durable on every commit.
    conn.execute_batch(
        "PRAGMA foreign_keys = ON; PRAGMA journal_mode = DELETE; PRAGMA synchronous = FULL;",
    )?;
    Ok(())
}

fn migrate(conn: &mut Connection, from: u32) -> Result<(), StoreError> {
    // Rebuilding a table that others refer to needs foreign keys off (SQLite's "making other
    // kinds of table schema changes"). They are checked before each migration commits.
    conn.pragma_update(None, "foreign_keys", false)?;
    let migrated = run_migrations(conn, from);
    conn.pragma_update(None, "foreign_keys", true)?;
    migrated
}

fn run_migrations(conn: &mut Connection, from: u32) -> Result<(), StoreError> {
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(from as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        let broken: i64 =
            tx.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })?;
        if broken > 0 {
            return Err(StoreError::corrupt(format!(
                "migration {} left {broken} broken references",
                i + 1
            )));
        }
        tx.pragma_update(None, "user_version", i as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

/// Moves the finished temporary file into place without ever replacing an existing file.
fn place(tmp: &Path, path: &Path) -> Result<(), StoreError> {
    match std::fs::hard_link(tmp, path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(StoreError::AlreadyExists),
        // File systems without hard links (e.g. FAT): fall back to a rename.
        Err(_) if path.exists() => Err(StoreError::AlreadyExists),
        Err(_) => Ok(std::fs::rename(tmp, path)?),
    }
}

/// Rejects anything that is not an SQLite database before SQLite touches it.
fn check_header(path: &Path) -> Result<(), StoreError> {
    let mut header = [0u8; 16];
    let mut file = File::open(path)?;
    if file.read_exact(&mut header).is_err() || &header != b"SQLite format 3\0" {
        return Err(StoreError::NotAnEventFile);
    }
    Ok(())
}

/// A file about to be attached: its details, computed before the book changes.
struct NewFile {
    filename: String,
    mime: &'static str,
    size: u64,
    sha256: String,
    added_at: OffsetDateTime,
}

impl NewFile {
    fn new(filename: &str, data: &[u8], added_at: OffsetDateTime) -> NewFile {
        NewFile {
            filename: filename.to_owned(),
            mime: sniff_mime(data),
            size: data.len() as u64,
            sha256: hex(&Sha256::digest(data)),
            added_at,
        }
    }

    fn add_to(&self, book: &mut Book, txn: TxnId) -> Result<AttachmentId, DomainError> {
        book.add_attachment(
            txn,
            &self.filename,
            self.mime,
            self.size,
            &self.sha256,
            self.added_at,
        )
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The type of an attachment, from its first bytes. Anything else is stored as-is.
fn sniff_mime(data: &[u8]) -> &'static str {
    match data {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [b'%', b'P', b'D', b'F', ..] => "application/pdf",
        [_, _, _, _, b'f', b't', b'y', b'p', brand @ ..]
            if [b"heic", b"heix", b"hevc", b"mif1"]
                .iter()
                .any(|b| brand.starts_with(*b)) =>
        {
            "image/heic"
        }
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_version_matches_the_migrations() {
        assert_eq!(MIGRATIONS.len(), SCHEMA_VERSION as usize);
    }

    #[test]
    fn sniffs_common_receipt_types() {
        assert_eq!(sniff_mime(b"\x89PNG\r\n\x1a\n...."), "image/png");
        assert_eq!(sniff_mime(b"\xFF\xD8\xFF\xE0...."), "image/jpeg");
        assert_eq!(sniff_mime(b"%PDF-1.7\n"), "application/pdf");
        assert_eq!(sniff_mime(b"\0\0\0\x18ftypheic\0\0"), "image/heic");
        assert_eq!(sniff_mime(b"hello"), "application/octet-stream");
        assert_eq!(sniff_mime(b""), "application/octet-stream");
    }
}
