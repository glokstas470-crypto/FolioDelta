//! Optional derived data only. The index never writes to the overlay database.
//! Rebuilding uses one SQLite transaction (including FTS and metadata). Readers
//! validate the pinned source edition and scanner version in one read snapshot.
use crate::{
    archive::Kind,
    browsable,
    core::Reader,
    reader_text::{document, normalized},
    title,
};
use anyhow::{anyhow, ensure, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub const NAME: &str = "reader-search-v1.sqlite3";
const APP: i64 = 0x46445349; // FDSI
const FORMAT: &str = "visible-substring-v1:trigram-sensitive:rust-lower:utf8";
const META: &str = "SELECT edition,format,docs,oversized FROM search_meta WHERE id=1";
#[derive(Clone, Debug)]
pub struct Meta {
    pub edition: String,
    pub format: String,
    pub docs: usize,
    pub oversized: usize,
}
fn meta(c: &Connection) -> Result<Option<Meta>> {
    Ok(c.query_row(META, [], |r| {
        Ok(Meta {
            edition: r.get(0)?,
            format: r.get(1)?,
            docs: r.get(2)?,
            oversized: r.get(3)?,
        })
    })
    .optional()?)
}
fn app(c: &Connection) -> Result<i64> {
    Ok(c.pragma_query_value(None, "application_id", |r| r.get(0))?)
}
fn tables(c: &Connection) -> Result<i64> {
    Ok(c.query_row(
        "SELECT count(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'",
        [],
        |r| r.get(0),
    )?)
}
fn safe_state(state: &Path) -> Result<PathBuf> {
    ensure!(
        state.join("overlay.sqlite3").is_file(),
        "Не найдено состояние библиотеки: {}",
        state.display()
    );
    for suffix in ["", "-shm", "-wal", "-journal"] {
        let f = state.join(format!("{NAME}{suffix}"));
        if let Ok(m) = fs::symlink_metadata(f) {
            ensure!(
                m.file_type().is_file(),
                "Путь индекса не является обычным файлом"
            );
        }
    }
    Ok(state.join(NAME))
}
pub fn bytes(state: &Path) -> u64 {
    ["", "-wal", "-shm", "-journal"]
        .iter()
        .filter_map(|s| fs::symlink_metadata(state.join(format!("{NAME}{s}"))).ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}
pub enum Mode {
    Ready(Index),
    Stale,
    Missing,
    Unavailable,
}
impl Mode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Ready(_) => "ready",
            Self::Stale => "stale",
            Self::Missing => "missing",
            Self::Unavailable => "unavailable",
        }
    }
}
pub struct Index {
    c: Connection,
    pub meta: Meta,
}
impl Index {
    pub fn inspect(state: &Path, edition: &str) -> Mode {
        let read = || -> Result<Mode> {
            let f = safe_state(state)?;
            if !f.exists() {
                return Ok(Mode::Missing);
            }
            let c = Connection::open_with_flags(
                f,
                OpenFlags::SQLITE_OPEN_READ_ONLY
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX
                    | OpenFlags::SQLITE_OPEN_NOFOLLOW,
            )?;
            c.busy_timeout(Duration::from_millis(100))?;
            c.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; BEGIN DEFERRED;")?;
            if app(&c)? != APP {
                return Ok(Mode::Unavailable);
            }
            if tables(&c)? == 0 {
                return Ok(Mode::Missing);
            }
            let Some(m) = meta(&c)? else {
                return Ok(Mode::Unavailable);
            };
            if m.edition != edition || m.format != FORMAT {
                return Ok(Mode::Stale);
            }
            c.prepare("SELECT path FROM docs WHERE docs MATCH ?1 LIMIT 1")?;
            Ok(Mode::Ready(Index { c, meta: m }))
        };
        read().unwrap_or(Mode::Unavailable)
    }
    /// FTS operators never come from the user: a double-quoted literal phrase
    /// of overlapping trigrams matches one contiguous substring. The two input
    /// fields and the query share Rust's Unicode lowercase + whitespace rules.
    fn sql(q: &str) -> (&'static str, &'static str, String) {
        if q.chars().take(3).count() < 3 {
            (
                "instr(title_key,?1)>0 OR instr(body_key,?1)>0",
                "CASE WHEN instr(title_key,?1)>0 THEN 0 ELSE 1 END, path",
                q.into(),
            )
        } else {
            (
                "docs MATCH ?1",
                "bm25(docs,0.0,0.0,8.0,1.0),path",
                format!("\"{}\"", q.replace('"', "\"\"")),
            )
        }
    }
    pub fn count(&self, q: &str) -> Result<usize> {
        let (clause, _, param) = Self::sql(q);
        Ok(self.c.query_row(
            &format!("SELECT count(*) FROM docs WHERE {clause}"),
            [param],
            |r| r.get(0),
        )?)
    }
    /// Stream CLI matches, and materialize at most one page in the browser.
    pub fn visit<F>(&self, q: &str, skip: usize, limit: Option<usize>, mut found: F) -> Result<()>
    where
        F: FnMut(Hit) -> Result<()>,
    {
        let (clause, order, param) = Self::sql(q);
        let sql=format!("SELECT path,title,CASE WHEN instr(title_key,?2)>0 THEN '' ELSE substr(body_key,max(1,instr(body_key,?2)-42),136+length(?2)) END, instr(body_key,?2)>43 FROM docs WHERE {clause} ORDER BY {order} LIMIT ?3 OFFSET ?4");
        let mut s = self.c.prepare(&sql)?;
        let mut rows = s.query(params![
            param,
            q,
            limit.map_or(-1, |x| i64::try_from(x).unwrap_or(i64::MAX)),
            i64::try_from(skip).unwrap_or(i64::MAX)
        ])?;
        while let Some(row) = rows.next()? {
            found(Hit {
                path: row.get(0)?,
                title: row.get(1)?,
                snippet: clip(&row.get::<_, String>(2)?, q, row.get(3)?),
            })?;
        }
        Ok(())
    }
}
fn clip(s: &str, q: &str, left: bool) -> String {
    if s.is_empty() {
        return String::new();
    }
    let budget = 135 + q.chars().count();
    let mut chars = s.chars();
    let prefix = chars.by_ref().take(budget).collect::<String>();
    let right = chars.next().is_some();
    let mut out = prefix.as_str();
    if let Some(m) = out.find(q) {
        if right {
            if let Some(last) = out.rfind(' ').filter(|&i| i >= m + q.len()) {
                out = &out[..last];
            }
        }
        if left {
            if let Some(space) = out.find(' ').filter(|&i| i < m) {
                out = out[space..].trim_start();
            }
        }
    }
    format!(
        "{}{}{}",
        if left { "… " } else { "" },
        out.trim(),
        if right { " …" } else { "" }
    )
}
pub struct Hit {
    pub path: String,
    pub title: String,
    pub snippet: String,
}
pub fn body(r: &Reader, e: &crate::archive::Entry) -> Result<Option<String>> {
    let Kind::Item(m) = &e.kind else {
        return Ok(Some(String::new()));
    };
    let bytes = r.read(&e.path)?;
    Ok(document(&e.path, m, &bytes, false).map(|d| normalized(&d.text).replace('\0', "\u{fffd}")))
}
pub fn build(state: &Path, force: bool) -> Result<(Meta, bool)> {
    let path = safe_state(state)?;
    let mut c = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    c.busy_timeout(Duration::from_secs(5))?;
    ensure!(
        app(&c)? == APP || (app(&c)? == 0 && tables(&c)? == 0),
        "Чужой файл на пути индекса: {}",
        path.display()
    );
    c.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL; PRAGMA temp_store=FILE; PRAGMA cache_size=-8192;")?;
    let mode: String = c.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    ensure!(
        mode.eq_ignore_ascii_case("wal"),
        "Нужна файловая система с поддержкой SQLite WAL."
    );
    let tx = c
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .context("Индекс занят. Дождитесь завершения другой сборки.")?;
    // All builders lock *before* opening the reader. If apply finishes during
    // this operation, the committed index has the OLD digest and is not used
    // by any reader of the new edition. No unchecked cross-database pointer.
    let r = Reader::open(state)?;
    if app(&tx)? == APP && !force && tables(&tx)? > 0 {
        if let Some(m) = meta(&tx)? {
            if m.edition == r.edition() && m.format == FORMAT {
                return Ok((m, false));
            }
        }
    }
    tx.pragma_update(None, "application_id", APP)?;
    tx.execute_batch("DROP TABLE IF EXISTS docs; DROP TABLE IF EXISTS search_meta;
        CREATE TABLE search_meta(id INTEGER PRIMARY KEY CHECK(id=1),edition TEXT NOT NULL,format TEXT NOT NULL,docs INTEGER NOT NULL,oversized INTEGER NOT NULL);
        CREATE VIRTUAL TABLE docs USING fts5(path UNINDEXED,title UNINDEXED,title_key,body_key,tokenize='trigram case_sensitive 1');")?;
    let mut n = 0;
    let mut oversized = 0;
    {
        let mut put =
            tx.prepare("INSERT INTO docs(path,title,title_key,body_key) VALUES(?1,?2,?3,?4)")?;
        for e in r.entries()? {
            if !browsable(&e) {
                continue;
            }
            let body = body(&r, &e)?.map_or_else(
                || {
                    oversized += 1;
                    String::new()
                },
                |d| d.to_lowercase(),
            );
            put.execute(params![
                e.path,
                title(&e),
                normalized(title(&e)).to_lowercase(),
                body
            ])?;
            n += 1;
        }
    }
    let m = Meta {
        edition: r.edition().into(),
        format: FORMAT.into(),
        docs: n,
        oversized,
    };
    tx.execute(
        "INSERT INTO search_meta VALUES(1,?1,?2,?3,?4)",
        params![m.edition, m.format, n, oversized],
    )?;
    tx.execute("INSERT INTO docs(docs) VALUES('optimize')", [])?;
    tx.commit()
        .map_err(|e| anyhow!(e))
        .context("Не удалось записать индекс; предыдущая сборка не заменена")?;
    Ok((m, true))
}

/// Remove only the generated search tables transactionally. Never unlink a
/// live WAL database: that could split two concurrent processes' view of it.
pub fn remove(state: &Path) -> Result<bool> {
    let p = safe_state(state)?;
    if !p.exists() {
        return Ok(true);
    }
    let mut c = Connection::open_with_flags(
        p,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    c.busy_timeout(Duration::from_millis(750))?;
    ensure!(
        app(&c)? == APP,
        "Это не производный поисковый индекс FolioDelta; файл не изменён."
    );
    c.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;")?;
    let tx = c
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .context("Индекс занят; дождитесь завершения сборки.")?;
    tx.execute_batch("DROP TABLE IF EXISTS docs; DROP TABLE IF EXISTS search_meta;")?;
    tx.commit()?;
    if c.execute_batch("VACUUM;").is_err() {
        return Ok(false);
    }
    let busy: i64 = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    Ok(busy == 0)
}
