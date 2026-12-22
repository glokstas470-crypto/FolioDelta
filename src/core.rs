//! FolioDelta v2/v3 wire formats and transactional read-through overlay.
//! The archive on disk is immutable. State contains only changed records.
use crate::archive::{Archive, Entry, Kind};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::BTreeSet,
    fs::{self, File},
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::NamedTempFile;

const MAGIC: &[u8; 8] = b"FOLIOD02";
#[path = "recipe.rs"]
mod recipe;
const MAGIC3: &[u8; 8] = b"FOLIOD03";
const DELTA: u8 = 4;
const MAX_DECODED: u64 = 64 << 30;
const MAX_RECORDS: usize = 4_000_000;
const ZSTD_WINDOW_LOG: u32 = 25;
const END: u8 = 0;
const DELETE: u8 = 1;
const ITEM: u8 = 2;
const REDIRECT: u8 = 3;
const DB_FILE: &str = "overlay.sqlite3";
const BLOCK_SIZE: usize = 512 << 10;
const MAX_TEXT: usize = 1 << 20;
pub const MAX_ITEM: usize = 256 << 20;

fn input_hash(r: &mut impl Read) -> Result<[u8; 32]> {
    let mut digest = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    Ok(digest.finalize().into())
}
pub fn file_sha256(path: &Path) -> Result<String> {
    Ok(hex(&input_hash(&mut File::open(path)?)?))
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{x:02x}")).collect()
}
fn expected_digest(s: &str) -> Result<String> {
    ensure!(
        s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()),
        "expected SHA-256 must be 64 hexadecimal digits"
    );
    Ok(s.to_ascii_lowercase())
}
fn put_string(w: &mut impl Write, s: &str) -> Result<()> {
    ensure!(s.len() <= MAX_TEXT, "record string exceeds v2 limit");
    w.write_all(&(s.len() as u32).to_le_bytes())?;
    w.write_all(s.as_bytes())?;
    Ok(())
}
fn take<const N: usize>(r: &mut impl Read) -> Result<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b)?;
    Ok(b)
}
fn get_string(r: &mut impl Read) -> Result<String> {
    let n = u32::from_le_bytes(take(r)?) as usize;
    ensure!(n <= MAX_TEXT, "record string exceeds v2 limit");
    let mut bytes = vec![0; n];
    r.read_exact(&mut bytes)?;
    Ok(String::from_utf8(bytes)?)
}
fn valid_key(s: &str) -> Result<()> {
    ensure!(
        !s.is_empty() && s.len() <= MAX_TEXT && !s.contains('\0'),
        "invalid entry key"
    );
    Ok(())
}
fn classify(e: &Entry) -> (u8, &str) {
    match &e.kind {
        Kind::Item(s) => (ITEM, s),
        Kind::Redirect(s) => (REDIRECT, s),
    }
}
fn index(a: &Archive) -> Result<Vec<Entry>> {
    let entries = a.entries()?;
    for e in &entries {
        valid_key(&e.path)?;
    }
    ensure!(
        entries.windows(2).all(|w| w[0].path < w[1].path),
        "unsorted or duplicate archive entries"
    );
    Ok(entries)
}
// Compress independent read blocks, not individual articles. Incompressible
// blocks are stored as bytes rather than growing the on-disk edition.
fn pack(data: &[u8]) -> Result<(u8, Cow<'_, [u8]>)> {
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), 9)?;
    encoder.include_checksum(true)?;
    encoder.window_log(22)?;
    encoder.set_pledged_src_size(Some(data.len() as u64))?;
    encoder.write_all(data)?;
    let buf = encoder.finish()?;
    if buf.len() < data.len() {
        Ok((1, Cow::Owned(buf)))
    } else {
        Ok((0, Cow::Borrowed(data)))
    }
}
fn unpack(codec: u8, count: usize, bytes: Vec<u8>) -> Result<Vec<u8>> {
    ensure!(
        count <= MAX_ITEM && bytes.len() <= MAX_ITEM,
        "oversized storage block"
    );
    match codec {
        0 => {
            ensure!(bytes.len() == count, "invalid raw block length");
            Ok(bytes)
        }
        1 => {
            let mut decoder =
                zstd::stream::read::Decoder::with_buffer(bytes.as_slice())?.single_frame();
            decoder.window_log_max(22)?;
            let mut input = decoder.take(count as u64 + 1);
            let mut out = Vec::with_capacity(count);
            input.read_to_end(&mut out)?;
            ensure!(out.len() == count, "invalid decoded block length");
            ensure!(
                input.into_inner().finish().is_empty(),
                "trailing storage block data"
            );
            Ok(out)
        }
        _ => bail!("unknown block codec"),
    }
}

// Only one bounded aggregate lives in memory. SQL records can reference the
// pending block because those references and its bytes commit together.
struct BlockBuilder {
    next: i64,
    pending: Vec<u8>,
}
impl BlockBuilder {
    fn new(db: &Connection) -> Result<Self> {
        let last: i64 = db.query_row("SELECT coalesce(max(id),0) FROM blocks", [], |r| r.get(0))?;
        Ok(Self {
            next: last.checked_add(1).context("block ID overflow")?,
            pending: Vec::new(),
        })
    }
    fn save(&mut self, db: &Connection, raw: &[u8]) -> Result<i64> {
        let id = self.next;
        let (codec, bytes) = pack(raw)?;
        db.execute(
            "INSERT INTO blocks VALUES(?1,?2,?3,?4)",
            params![id, codec, raw.len() as i64, bytes.as_ref()],
        )?;
        self.next = id.checked_add(1).context("block ID overflow")?;
        Ok(id)
    }
    fn flush(&mut self, db: &Connection) -> Result<()> {
        if !self.pending.is_empty() {
            let mut buf = std::mem::take(&mut self.pending);
            self.save(db, &buf)?;
            buf.clear();
            self.pending = buf;
        }
        Ok(())
    }
    fn add(
        &mut self,
        db: &Connection,
        reader: &mut impl Read,
        len: usize,
    ) -> Result<(Option<i64>, usize)> {
        if len == 0 {
            return Ok((None, 0));
        }
        if self.pending.len() + len > BLOCK_SIZE {
            self.flush(db)?;
        }
        if len > BLOCK_SIZE {
            let mut body = vec![0; len];
            reader.read_exact(&mut body)?;
            return Ok((Some(self.save(db, &body)?), 0));
        }
        let start = self.pending.len();
        self.pending.resize(start + len, 0);
        reader.read_exact(&mut self.pending[start..])?;
        Ok((Some(self.next), start))
    }
}
fn encode_item(w: &mut impl Write, data: &[u8]) -> Result<()> {
    ensure!(
        data.len() <= MAX_ITEM,
        "changed item larger than the v2 limit of 256 MiB"
    );
    w.write_all(&(data.len() as u32).to_le_bytes())?;
    w.write_all(data)?;
    Ok(())
}
struct BoundedWriter<W> {
    inner: W,
    remaining: u64,
}
impl<W: Write> Write for BoundedWriter<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if b.len() as u64 > self.remaining {
            return Err(io::Error::other("patch decoded-size limit exceeded"));
        }
        let n = self.inner.write(b)?;
        self.remaining -= n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
fn transport_writer<W: Write>(
    w: W,
) -> Result<BoundedWriter<zstd::stream::write::Encoder<'static, W>>> {
    let mut encoder = zstd::stream::write::Encoder::new(w, 9)?;
    encoder.include_checksum(true)?;
    encoder.window_log(23)?;
    Ok(BoundedWriter {
        inner: encoder,
        remaining: MAX_DECODED,
    })
}

fn fsync_dir(p: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        File::open(p)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = p;
    Ok(())
}

/// Publish a new patch file; an existing destination is never overwritten.
/// Editions are identities of the actual complete ZIM bytes, not header UUIDs.
pub fn publish(old: &Path, new: &Path, out: &Path) -> Result<String> {
    Ok(publish_report(old, new, out)?.0)
}
pub(crate) fn publish_report(
    old: &Path,
    new: &Path,
    out: &Path,
) -> Result<(String, crate::offers::Report)> {
    ensure!(!out.exists(), "patch destination already exists");
    let old_hash = input_hash(&mut File::open(old)?)?;
    let new_hash = input_hash(&mut File::open(new)?)?;
    ensure!(old_hash != new_hash, "identical archive editions");
    let mut report =
        crate::offers::Report::new(hex(&old_hash), hex(&new_hash), fs::metadata(new)?.len());
    let oa = Archive::open(old)?;
    let na = Archive::open(new)?;
    let olds = index(&oa)?;
    let news = index(&na)?;
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut full = NamedTempFile::new_in(parent)?;
    let mut delta = NamedTempFile::new_in(parent)?;
    {
        fn writer<'a>(
            file: &'a mut File,
            magic: &[u8; 8],
            old: &[u8],
            new: &[u8],
        ) -> Result<BoundedWriter<zstd::stream::write::Encoder<'static, BufWriter<&'a mut File>>>>
        {
            let mut w = BufWriter::new(file);
            w.write_all(magic)?;
            w.write_all(old)?;
            w.write_all(new)?;
            transport_writer(w)
        }
        let mut w = writer(full.as_file_mut(), MAGIC, &old_hash, &new_hash)?;
        let mut v = writer(delta.as_file_mut(), MAGIC3, &old_hash, &new_hash)?;
        ensure!(
            olds.len() + news.len() <= MAX_RECORDS,
            "edition catalogs exceed record limit"
        );
        let (mut i, mut j) = (0, 0);
        while i < olds.len() || j < news.len() {
            if i < olds.len() && (j == news.len() || olds[i].path < news[j].path) {
                report.removed += 1;
                for stream in [&mut w, &mut v] {
                    stream.write_all(&[DELETE])?;
                    put_string(stream, &olds[i].path)?;
                }
                i += 1;
                continue;
            }
            let n = &news[j];
            j += 1;
            let k = n.path.as_str();
            let o = if i < olds.len() && olds[i].path == n.path {
                i += 1;
                Some(&olds[i - 1])
            } else {
                None
            };
            let (op, value) = classify(n);
            let same_meta = o
                .map(|x| x.title == n.title && classify(x) == (op, value))
                .unwrap_or(false);
            if same_meta && op == REDIRECT {
                continue;
            }
            let old_body = if op == ITEM && o.is_some_and(|x| matches!(x.kind, Kind::Item(_))) {
                Some(
                    oa.read(k)
                        .with_context(|| format!("read previous article: {k}"))?,
                )
            } else {
                None
            };
            let data = if op == ITEM {
                let bytes = na
                    .read(k)
                    .with_context(|| format!("read new article: {k}"))?;
                if same_meta && old_body.as_deref() == Some(bytes.as_slice()) {
                    continue;
                }
                Some(bytes)
            } else {
                valid_key(value)?;
                None
            };
            if o.is_some() {
                report.modified += 1;
            } else {
                report.added += 1;
            }
            if let Some(bytes) = &data {
                report.changed_item_bytes += bytes.len() as u64;
            }
            let edits = old_body
                .as_deref()
                .zip(data.as_deref())
                .and_then(|(a, b)| recipe::make(a, b));
            for (stream, kind, bytes) in [
                (&mut w, op, data.as_deref()),
                (
                    &mut v,
                    if edits.is_some() { DELTA } else { op },
                    edits.as_deref().or(data.as_deref()),
                ),
            ] {
                stream.write_all(&[kind])?;
                put_string(stream, k)?;
                put_string(stream, &n.title)?;
                put_string(stream, value)?;
                if let Some(bytes) = bytes {
                    encode_item(stream, bytes)?;
                }
            }
        }
        for mut stream in [w, v] {
            stream.write_all(&[END])?;
            stream.inner.finish()?.flush()?;
        }
    }
    let staged = if delta.as_file().metadata()?.len() < full.as_file().metadata()?.len() {
        delta
    } else {
        full
    };
    staged.as_file().sync_all()?;
    let digest = file_sha256(staged.path())?;
    staged.persist_noclobber(out).map_err(|e| e.error)?;
    fsync_dir(parent)?;
    Ok((digest, report))
}

const SCHEMA: &str = "
CREATE TABLE meta(id INTEGER PRIMARY KEY CHECK(id=1), version INTEGER NOT NULL, base_path TEXT NOT NULL, base_hash TEXT NOT NULL, head TEXT NOT NULL);
CREATE TABLE editions(hash TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE TABLE blocks(id INTEGER PRIMARY KEY, codec INTEGER NOT NULL CHECK(codec IN (0,1)), raw_len INTEGER NOT NULL CHECK(raw_len>0), bytes BLOB NOT NULL);
CREATE TABLE records(path TEXT PRIMARY KEY, op INTEGER NOT NULL CHECK(op IN (1,2,3)), title TEXT NOT NULL, arg TEXT NOT NULL, block_id INTEGER REFERENCES blocks(id) DEFERRABLE INITIALLY DEFERRED, off INTEGER NOT NULL CHECK(off>=0), len INTEGER NOT NULL CHECK(len>=0), CHECK((block_id IS NULL AND len=0 AND off=0) OR (block_id IS NOT NULL AND op=2 AND len>0))) WITHOUT ROWID;
CREATE INDEX block_refs ON records(block_id) WHERE block_id IS NOT NULL;";
pub fn init(base: &Path, state: &Path) -> Result<()> {
    let digest = file_sha256(base)?;
    init_hashed(base, state, &digest)
}
/// For internal callers that already hashed the same immutable file.
pub(crate) fn init_hashed(base: &Path, state: &Path, digest: &str) -> Result<()> {
    let digest = expected_digest(digest)?;
    let base = fs::canonicalize(base)?;
    let base_path = base
        .to_str()
        .context("base filename must be representable as UTF-8")?;
    // Validate the supported namespace/entry directory before committing an
    // attachment. Bodies are intentionally validated lazily on access.
    let archive = Archive::open(&base)?;
    drop(index(&archive)?);
    fs::create_dir_all(state)?;
    let mut db = Connection::open(state.join(DB_FILE))?;
    db.busy_timeout(Duration::from_secs(10))?;
    db.execute_batch("PRAGMA auto_vacuum=FULL; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(SCHEMA)
        .context("initialize state (it may already be initialized)")?;
    tx.execute(
        "INSERT INTO meta VALUES(1,2,?1,?2,?2)",
        params![base_path, digest],
    )?;
    tx.execute("INSERT INTO editions VALUES(?1)", [&digest])?;
    tx.commit()?;
    fsync_dir(state)?;
    Ok(())
}
fn connect(state: &Path, write: bool) -> Result<Connection> {
    let flags = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let db = Connection::open_with_flags(state.join(DB_FILE), flags)
        .context("open initialized FolioDelta state")?;
    db.busy_timeout(Duration::from_secs(10))?;
    if write {
        db.execute_batch("PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;")?;
    }
    Ok(db)
}
pub(crate) fn stored_base(state: &Path) -> Result<(PathBuf, String, String)> {
    meta(&connect(state, false)?)
}
/// Rebind an existing library entry after its caller has verified the bytes at
/// a new location. A different content identity must never inherit history.
pub(crate) fn rebind_hashed(state: &Path, new_base: &Path, digest: &str) -> Result<()> {
    let digest = expected_digest(digest)?;
    let path = fs::canonicalize(new_base)?;
    ensure!(path.is_file(), "new base must be a regular file");
    let mut db = connect(state, true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (_, base_digest, _) = meta(&tx)?;
    ensure!(base_digest == digest, "base archive SHA-256 mismatch");
    tx.execute(
        "UPDATE meta SET base_path=?1 WHERE id=1",
        [path.to_str().context("base filename must be UTF-8")?],
    )?;
    tx.commit()?;
    Ok(())
}
fn meta(db: &Connection) -> Result<(PathBuf, String, String)> {
    let (v, p, b, h): (i64, String, String, String) = db.query_row(
        "SELECT version,base_path,base_hash,head FROM meta WHERE id=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    ensure!(v == 2 || v == 3, "unsupported state version: {v}");
    Ok((PathBuf::from(p), b, h))
}
struct HashRead<R> {
    inner: R,
    digest: Sha256,
}
impl<R: Read> Read for HashRead<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(b)?;
        self.digest.update(&b[..n]);
        Ok(n)
    }
}

/// Apply in one SQLite transaction. Verify the publisher-supplied digest (not a
/// signature) before parsing, and hash the bytes consumed again before commit.
pub fn apply(state: &Path, patch: &Path, expected: &str) -> Result<()> {
    apply_inner(state, patch, expected, || {})
}
fn apply_inner(
    state: &Path,
    patch: &Path,
    expected: &str,
    before_commit: impl FnOnce(),
) -> Result<()> {
    let expected = expected_digest(expected)?;
    let mut f = File::open(patch)?;
    ensure!(
        hex(&input_hash(&mut f)?) == expected,
        "patch SHA-256 mismatch"
    );
    f.seek(SeekFrom::Start(0))?;
    let mut wire = BufReader::new(HashRead {
        inner: f,
        digest: Sha256::new(),
    });
    let magic = take::<8>(&mut wire)?;
    let is3 = &magic == MAGIC3;
    ensure!(
        &magic == MAGIC || is3,
        "invalid patch magic or unsupported format version"
    );
    let source = hex(&take::<32>(&mut wire)?);
    let target = hex(&take::<32>(&mut wire)?);
    ensure!(source != target, "patch must change edition");
    let mut db = connect(state, true)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (base, base_hash, head) = meta(&tx)?;
    ensure!(source == head, "patch source is not the current edition");
    ensure!(
        file_sha256(&base)? == base_hash,
        "base archive SHA-256 mismatch"
    );
    tx.execute("INSERT INTO editions VALUES(?1)", [&target])
        .context("target edition already visited")?;
    let mut decoder = zstd::stream::read::Decoder::with_buffer(&mut wire)?.single_frame();
    decoder.window_log_max(ZSTD_WINDOW_LOG)?;
    let mut r = decoder.take(MAX_DECODED + 1);
    let mut count = 0usize;
    let mut previous = String::new();
    let mut blocks = BlockBuilder::new(&tx)?;
    // Schema migration and writes are one transaction; a bad first v3 patch
    // leaves the original schema-2 state usable in the previous application.
    if is3 && state_version(&tx)? == 2 {
        tx.execute_batch("ALTER TABLE records ADD COLUMN base_delta INTEGER NOT NULL DEFAULT 0 CHECK(base_delta IN(0,1)); UPDATE meta SET version=3 WHERE id=1;")?;
    }
    let mut prior: Option<Reader> = None;
    let mut effective_bytes = 0u64;
    {
        let mut insert =
            tx.prepare("INSERT OR REPLACE INTO records(path,op,title,arg,block_id,off,len) VALUES(?1,?2,?3,?4,?5,?6,?7)")?;
        loop {
            let op = take::<1>(&mut r)?[0];
            if op == END {
                break;
            }
            ensure!(
                [DELETE, ITEM, REDIRECT].contains(&op) || (is3 && op == DELTA),
                "unknown patch record"
            );
            count += 1;
            ensure!(count <= MAX_RECORDS, "too many patch records");
            let path = get_string(&mut r)?;
            valid_key(&path)?;
            ensure!(path > previous, "duplicate or unordered patch record");
            let (title, arg) = if op == DELETE {
                (String::new(), String::new())
            } else {
                (get_string(&mut r)?, get_string(&mut r)?)
            };
            if op == REDIRECT {
                valid_key(&arg)?;
            }
            let mut relative = false;
            let (block, offset, len) = if op == ITEM || op == DELTA {
                let size = u32::from_le_bytes(take(&mut r)?) as usize;
                ensure!(
                    size <= MAX_ITEM && (size as u64) < r.limit(),
                    "oversized patch item"
                );
                if op == DELTA {
                    ensure!(size <= recipe::LIMIT, "oversized byte recipe");
                    let mut edits = vec![0; size];
                    r.read_exact(&mut edits)?;
                    if prior.is_none() {
                        prior = Some(Reader::open_after_fingerprint(state, &base, &base_hash)?);
                    }
                    let reader = prior.as_ref().unwrap();
                    ensure!(
                        reader
                            .entry(&path)?
                            .is_some_and(|e| matches!(e.kind, Kind::Item(_))),
                        "delta requires previous item at the same path"
                    );
                    let old = reader.read(&path)?;
                    let new = recipe::expand(&old, &edits)?;
                    effective_bytes += new.len() as u64;
                    // If source was the base, reuse validated instructions.
                    // Otherwise compile directly against the actual immutable
                    // base, never against an intermediate overlay recipe.
                    let stored = if reader.origin(&path)? == Some("base") {
                        relative = true;
                        edits
                    } else if reader
                        .base
                        .binary_search_by(|e| e.path.as_str().cmp(&path))
                        .ok()
                        .is_some_and(|i| matches!(reader.base[i].kind, Kind::Item(_)))
                    {
                        let base_body = reader.archive.read(&path)?;
                        if let Some(d) = recipe::make(&base_body, &new) {
                            relative = true;
                            d
                        } else {
                            new
                        }
                    } else {
                        new
                    };
                    let (id, off) = blocks.add(&tx, &mut stored.as_slice(), stored.len())?;
                    (id, off, stored.len())
                } else {
                    effective_bytes += size as u64;
                    let (id, off) = blocks.add(&tx, &mut r, size)?;
                    (id, off, size)
                }
            } else {
                (None, 0, 0)
            };
            ensure!(
                effective_bytes <= MAX_DECODED,
                "total restored body limit exceeded"
            );
            insert.execute(params![
                path,
                if op == DELTA { ITEM } else { op },
                title,
                arg,
                block,
                offset as i64,
                len as i64
            ])?;
            if relative {
                tx.execute("UPDATE records SET base_delta=1 WHERE path=?1", [&path])?;
            }
            previous = path;
        }
    }
    ensure!(r.limit() > 0, "patch decoded-size limit exceeded");
    ensure!(
        r.read(&mut [0u8; 1])? == 0,
        "trailing decompressed patch records"
    );
    // finish() recovers the exact buffered input, including bytes prefetched
    // but not consumed by the first frame. Reject concatenated frames and junk.
    let wire_ref = r.into_inner().finish();
    ensure!(
        wire_ref.read(&mut [0u8; 1])? == 0,
        "trailing compressed patch bytes"
    );
    ensure!(
        hex(&wire.into_inner().digest.finalize()) == expected,
        "patch changed during application"
    );
    drop(prior);
    blocks.flush(&tx)?;
    // A previous edition might still have readers: WAL preserves their MVCC
    // snapshot while this write transaction collects blocks with no live range.
    tx.execute(
        "DELETE FROM blocks WHERE NOT EXISTS(SELECT 1 FROM records WHERE block_id=blocks.id)",
        [],
    )?;
    tx.execute("UPDATE meta SET head=?1 WHERE id=1", [&target])?;
    before_commit();
    tx.commit()?;
    Ok(())
}
fn state_version(db: &Connection) -> Result<i64> {
    Ok(db.query_row("SELECT version FROM meta WHERE id=1", [], |r| r.get(0))?)
}
type Rec = (u8, String, String);
fn row_meta(r: &rusqlite::Row<'_>) -> rusqlite::Result<Rec> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
}
fn to_entry(path: &str, (op, title, arg): Rec) -> Result<Option<Entry>> {
    let kind = match op {
        DELETE => return Ok(None),
        ITEM => Kind::Item(arg),
        REDIRECT => Kind::Redirect(arg),
        _ => bail!("invalid overlay operation"),
    };
    Ok(Some(Entry {
        path: path.to_owned(),
        title,
        kind,
    }))
}
/// A consistent read snapshot, pinned to the edition seen by open(). Opening
/// hashes the immutable base once; retain the Reader for a browse session.
pub struct Reader {
    db: Connection,
    archive: Archive,
    base: Vec<Entry>,
    head: String,
    schema: i64,
    block_cache: RefCell<Option<(i64, Vec<u8>)>>,
}
impl Reader {
    pub fn open(state: &Path) -> Result<Self> {
        Self::open_checked(state, None)
    }
    /// Avoid hashing the same immutable file twice during a single call. Both
    /// its canonical path and the freshly measured digest must match this
    /// pinned database snapshot; a cached directory hint is not a fingerprint.
    pub(crate) fn open_after_fingerprint(
        state: &Path,
        freshly_hashed_base: &Path,
        digest: &str,
    ) -> Result<Self> {
        let base = fs::canonicalize(freshly_hashed_base)?;
        Self::open_checked(state, Some((&base, digest)))
    }
    fn open_checked(state: &Path, proof: Option<(&Path, &str)>) -> Result<Self> {
        let db = connect(state, false)?;
        db.execute_batch("BEGIN DEFERRED;")?;
        let (path, hash, head) = meta(&db)?;
        if let Some((base, digest)) = proof {
            ensure!(
                base == path && expected_digest(digest)? == hash,
                "fresh fingerprint does not match the attached base"
            );
        } else {
            ensure!(file_sha256(&path)? == hash, "base archive SHA-256 mismatch");
        }
        let schema = state_version(&db)?;
        let archive = Archive::open(&path)?;
        let base = index(&archive)?;
        Ok(Self {
            db,
            archive,
            base,
            head,
            schema,
            block_cache: RefCell::new(None),
        })
    }
    pub fn edition(&self) -> &str {
        &self.head
    }
    /// Storage provenance of the requested catalog entry, not its redirect target.
    pub fn origin(&self, path: &str) -> Result<Option<&'static str>> {
        let sql = if self.schema >= 3 {
            "SELECT op,base_delta FROM records WHERE path=?1"
        } else {
            "SELECT op,0 FROM records WHERE path=?1"
        };
        let record: Option<(u8, bool)> = self
            .db
            .query_row(sql, [path], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        Ok(match record {
            Some((DELETE, _)) => None,
            Some((_, true)) => Some("base-delta"),
            Some(_) => Some("overlay"),
            None => self
                .base
                .binary_search_by(|e| e.path.as_str().cmp(path))
                .ok()
                .map(|_| "base"),
        })
    }
    pub fn entry(&self, path: &str) -> Result<Option<Entry>> {
        match self
            .db
            .query_row(
                "SELECT op,title,arg FROM records WHERE path=?1",
                [path],
                row_meta,
            )
            .optional()?
        {
            Some(row) => to_entry(path, row),
            None => Ok(self
                .base
                .binary_search_by(|e| e.path.as_str().cmp(path))
                .ok()
                .map(|i| self.base[i].clone())),
        }
    }
    pub fn entries(&self) -> Result<Vec<Entry>> {
        let mut out = Vec::with_capacity(self.base.len());
        let mut i = 0;
        let mut stmt = self
            .db
            .prepare("SELECT path,op,title,arg FROM records ORDER BY path")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let p: String = r.get(0)?;
            while i < self.base.len() && self.base[i].path < p {
                out.push(self.base[i].clone());
                i += 1;
            }
            if i < self.base.len() && self.base[i].path == p {
                i += 1;
            }
            if let Some(e) = to_entry(&p, (r.get(1)?, r.get(2)?, r.get(3)?))? {
                out.push(e);
            }
        }
        out.extend_from_slice(&self.base[i..]);
        Ok(out)
    }
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let mut path = path.to_owned();
        let mut seen = BTreeSet::new();
        loop {
            ensure!(
                seen.len() < 64 && seen.insert(path.clone()),
                "redirect cycle or depth limit"
            );
            let e = self
                .entry(&path)?
                .with_context(|| format!("entry not found: {path}"))?;
            if let Kind::Redirect(target) = e.kind {
                path = target;
                continue;
            }
            let sql = if self.schema >= 3 {
                "SELECT block_id,off,len,base_delta FROM records WHERE path=?1 AND op=2"
            } else {
                "SELECT block_id,off,len,0 FROM records WHERE path=?1 AND op=2"
            };
            let row: Option<(Option<i64>, usize, usize, bool)> = self
                .db
                .query_row(sql, [&path], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .optional()?;
            if let Some((id, off, len, relative)) = row {
                let restore = |bytes: Vec<u8>| -> Result<Vec<u8>> {
                    if relative {
                        recipe::expand(&self.archive.read(&path)?, &bytes)
                    } else {
                        Ok(bytes)
                    }
                };

                let Some(id) = id else {
                    ensure!(off == 0 && len == 0, "invalid empty item");
                    return restore(Vec::new());
                };
                let end = off.checked_add(len).context("block range overflow")?;
                ensure!(end <= MAX_ITEM, "out-of-range article");
                let slice = |buf: &[u8]| -> Result<Vec<u8>> {
                    Ok(buf
                        .get(off..end)
                        .context("invalid article block range")?
                        .to_vec())
                };
                let mut cache = self.block_cache.borrow_mut();
                if let Some((_, buf)) = cache.as_ref().filter(|(cached, _)| *cached == id) {
                    return restore(slice(buf)?);
                }
                let (codec,size,stored):(u8,usize,Vec<u8>)=self.db.query_row(
                    "SELECT codec,raw_len,bytes FROM blocks WHERE id=?1 AND raw_len<=?2 AND length(bytes)<=?2",
                    params![id,MAX_ITEM as i64],|r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
                let bytes = unpack(codec, size, stored)?;
                if size > BLOCK_SIZE {
                    ensure!(
                        off == 0 && len == size,
                        "oversized block must contain exactly one item"
                    );
                    return restore(bytes);
                }
                let result = slice(&bytes)?;
                *cache = Some((id, bytes));
                return restore(result);
            }
            return self.archive.read(&path);
        }
    }
}

#[cfg(test)]
#[path = "core_tests.rs"]
mod tests;
