//! Personal library state: a stat hint finds the durable SHA-256-named state.
//! Hints only accelerate lookup. The reader still independently checks the
//! immutable base when opening a session. No original archive is written here.
use crate::core;
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn root_dir() -> Result<PathBuf> {
    let root = if let Some(p) = env::var_os("FOLIODELTA_HOME") {
        PathBuf::from(p)
    } else if cfg!(windows) {
        PathBuf::from(
            env::var_os("LOCALAPPDATA")
                .context("LOCALAPPDATA is not set; specify an absolute FOLIODELTA_HOME")?,
        )
        .join("FolioDelta")
    } else if let Some(x) = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        x.join("foliodelta")
    } else {
        PathBuf::from(
            env::var_os("HOME").context("HOME is not set; specify an absolute FOLIODELTA_HOME")?,
        )
        .join(".local/share/foliodelta")
    };
    ensure!(root.is_absolute(), "library location must be absolute");
    Ok(root)
}

fn private_dir(p: &Path) -> Result<()> {
    let mut dir = fs::DirBuilder::new();
    dir.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.create(p)?;
    let m = fs::symlink_metadata(p)?;
    ensure!(
        m.is_dir(),
        "expected a private library directory, not a file or symlink: {}",
        p.display()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(m.permissions().mode() & 0o077 == 0,
            "private library folder is accessible to other users; choose a private FOLIODELTA_HOME or restrict permissions on {}", p.display());
    }
    Ok(())
}

fn stamp(m: &fs::Metadata) -> Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!(
            "u:{}:{}:{}:{}:{}:{}:{}",
            m.dev(),
            m.ino(),
            m.len(),
            m.mtime(),
            m.mtime_nsec(),
            m.ctime(),
            m.ctime_nsec()
        ))
    }
    #[cfg(not(unix))]
    {
        let t = m
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)
            .context("unsupported archive timestamp")?;
        Ok(format!(
            "w:{}:{}:{}",
            m.len(),
            t.as_secs(),
            t.subsec_nanos()
        ))
    }
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|n| n.is_ascii_digit() || (b'a'..=b'f').contains(&n))
}

pub fn state_for(base: &Path) -> Result<PathBuf> {
    Ok(lookup(base, &root_dir()?)?.0)
}
struct Proof {
    source: PathBuf,
    digest: String,
    stamp: String,
}
/// Cold attachment already fingerprinted this exact file. Reuse the proof only
/// in this call; a later invocation with a stat hint still verifies all bytes.
pub(crate) fn open_for(base: &Path) -> Result<(PathBuf, core::Reader)> {
    let (state, fresh) = lookup(base, &root_dir()?)?;
    let reader = if let Some(p) = fresh {
        ensure!(
            stamp(&fs::metadata(&p.source)?)? == p.stamp,
            "archive changed after identification; reopen"
        );
        let r = core::Reader::open_after_fingerprint(&state, &p.source, &p.digest)?;
        ensure!(
            stamp(&fs::metadata(&p.source)?)? == p.stamp,
            "archive changed while opening; reopen"
        );
        r
    } else {
        core::Reader::open(&state)?
    };
    Ok((state, reader))
}

#[cfg(test)]
fn locate(base: &Path, root: &Path) -> Result<PathBuf> {
    Ok(lookup(base, root)?.0)
}
fn lookup(base: &Path, root: &Path) -> Result<(PathBuf, Option<Proof>)> {
    ensure!(
        base.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("zim")),
        "select one single-part .zim file"
    );
    let base = fs::canonicalize(base).context("open the supplied .zim file")?;
    let input = base
        .to_str()
        .context("the selected archive path must be valid UTF-8")?;
    let m = fs::metadata(&base)?;
    ensure!(m.is_file(), "expected a regular ZIM file");
    let key = stamp(&m)?;
    private_dir(root)?;
    let states = root.join("states");
    private_dir(&states)?;
    // A cross-process lock serializes initialization and repointing only. The
    // long-lived reader never holds it. No edition updates or downloads here.
    let guard = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("library.lock"))?;
    guard.lock()?;
    let registry = Connection::open(root.join("library.sqlite3"))?;
    registry.execute_batch("CREATE TABLE IF NOT EXISTS hints(path TEXT PRIMARY KEY, stat TEXT NOT NULL, digest TEXT NOT NULL) WITHOUT ROWID;")?;
    let hint: Option<String> = registry
        .query_row(
            "SELECT digest FROM hints WHERE path=?1 AND stat=?2",
            params![input, key],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = hint.filter(|s| digest(s)) {
        let state = states.join(&id);
        if state.is_dir() {
            let (registered, stored, _) = core::stored_base(&state)
                .context("library state cannot be read; it was not replaced")?;
            ensure!(
                stored == id,
                "library state identity mismatch; original files and state left unchanged"
            );
            if registered == base {
                return Ok((state, None));
            }
        }
    }
    eprintln!("Проверяю SHA-256 исходного архива: {}", base.display());
    let id = core::file_sha256(&base)?;
    ensure!(
        key == stamp(&fs::metadata(&base)?)?,
        "archive changed during identification; try again"
    );
    let state = states.join(&id);
    if state.try_exists()? {
        let (registered, stored, _) = core::stored_base(&state)
            .context("existing library state cannot be read; it was not replaced")?;
        ensure!(stored == id, "library state identity mismatch");
        if registered != base {
            core::rebind_hashed(&state, &base, &id)?;
        }
    } else {
        let staging = tempfile::Builder::new()
            .prefix(".attaching-")
            .tempdir_in(&states)?;
        core::init_hashed(&base, staging.path(), &id)?;
        ensure!(
            key == stamp(&fs::metadata(&base)?)?,
            "archive changed while attaching; try again"
        );
        fs::rename(staging.path(), &state).context("publish initialized library state")?;
    }
    registry.execute("INSERT INTO hints VALUES(?1,?2,?3) ON CONFLICT(path) DO UPDATE SET stat=excluded.stat,digest=excluded.digest",params![input,key,id])?;
    Ok((
        state,
        Some(Proof {
            source: base,
            digest: id,
            stamp: key,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn image(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join(name)
    }
    #[test]
    fn same_archive_reopens_and_move_preserves_editions() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("library & tests");
        let path = tmp.path().join("my atlas book.zim");
        fs::copy(image("base.zim"), &path).unwrap();
        let s = locate(&path, &root).unwrap();
        let id = core::file_sha256(&path).unwrap();
        assert_eq!(s.file_name().unwrap().to_str().unwrap(), id);
        let sample =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/legacy-v01/edition-1.fdp");
        core::apply(&s, &sample, &core::file_sha256(&sample).unwrap()).unwrap();
        let head = core::stored_base(&s).unwrap().2;
        assert_ne!(head, id);
        assert_eq!(s, locate(&path, &root).unwrap());
        let renamed = tmp.path().join("moved book.ZIM");
        fs::rename(path, &renamed).unwrap();
        assert_eq!(s, locate(&renamed, &root).unwrap());
        assert_eq!(core::Reader::open(&s).unwrap().edition(), head);
        assert_eq!(core::file_sha256(&renamed).unwrap(), id);
    }
    #[test]
    fn changed_file_gets_separate_state_and_bad_input_keeps_old_state() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("library");
        let input = tmp.path().join("sample.zim");
        fs::copy(image("base.zim"), &input).unwrap();
        let a = locate(&input, &root).unwrap();
        fs::copy(image("update-1.zim"), &input).unwrap();
        let b = locate(&input, &root).unwrap();
        assert_ne!(a, b);
        fs::write(&input, b"not an archive").unwrap();
        assert!(locate(&input, &root).is_err());
        assert_eq!(fs::read_dir(root.join("states")).unwrap().count(), 2);
    }
}
