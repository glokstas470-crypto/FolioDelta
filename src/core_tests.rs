//! Wire and transaction tests. ZIM/application interoperability is covered by
//! the independent integration fixtures; these tests isolate the state engine.
use super::*;
use std::process::{self, Command};

fn test_tmp() -> Result<tempfile::TempDir> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("core-tests");
    fs::create_dir_all(&dir)?;
    Ok(tempfile::tempdir_in(dir)?)
}
fn fake_state(root: &Path) -> Result<String> {
    let base = root.join("immutable-demo");
    fs::write(&base, b"opaque bytes for state transaction tests")?;
    let h = file_sha256(&base)?;
    let db = Connection::open(root.join(DB_FILE))?;
    db.execute_batch("PRAGMA journal_mode=WAL;")?;
    db.execute_batch(SCHEMA)?;
    db.execute(
        "INSERT INTO meta VALUES(1,2,?1,?2,?2)",
        params![base.to_str().unwrap(), h],
    )?;
    db.execute("INSERT INTO editions VALUES(?1)", [&h])?;
    Ok(h)
}
fn patch(
    root: &Path,
    name: &str,
    src: &str,
    dst: &str,
    records: &[(u8, &str, &[u8])],
) -> Result<PathBuf> {
    let file = root.join(name);
    let mut w = BufWriter::new(File::create(&file)?);
    w.write_all(if records.iter().any(|r| r.0 == DELTA) {
        MAGIC3
    } else {
        MAGIC
    })?;
    for digest in [src, dst] {
        for i in (0..64).step_by(2) {
            w.write_all(&[u8::from_str_radix(&digest[i..i + 2], 16)?])?;
        }
    }
    let mut w = transport_writer(w)?;
    for &(op, path, bytes) in records {
        w.write_all(&[op])?;
        put_string(&mut w, path)?;
        if op != DELETE {
            put_string(&mut w, "Example")?;
            put_string(
                &mut w,
                if op == ITEM || op == DELTA {
                    "text/plain"
                } else {
                    "target"
                },
            )?;
        }
        if op == ITEM || op == DELTA {
            encode_item(&mut w, bytes)?;
        }
    }
    w.write_all(&[END])?;
    w.inner.finish()?.flush()?;
    Ok(file)
}
fn state_counts(root: &Path) -> Result<(String, i64, i64)> {
    let db = connect(root, false)?;
    let (_, _, head) = meta(&db)?;
    Ok((
        head,
        db.query_row("SELECT count(*) FROM records", [], |r| r.get(0))?,
        db.query_row("SELECT count(*) FROM editions", [], |r| r.get(0))?,
    ))
}
#[test]
fn raw_zstd_and_truncation() {
    for original in [vec![], vec![0xfe], vec![b'x'; 100_000]] {
        let (codec, buf) = pack(&original).unwrap();
        assert_eq!(
            unpack(codec, original.len(), buf.to_vec()).unwrap(),
            original
        );
        if codec == 1 {
            assert!(unpack(codec, original.len(), buf[..buf.len() - 1].to_vec()).is_err());
            assert!(unpack(codec, original.len() - 1, buf.to_vec()).is_err());
            let mut trailing = buf.to_vec();
            trailing.push(0);
            assert!(unpack(codec, original.len(), trailing).is_err());
            let mut corrupt = buf.to_vec();
            *corrupt.last_mut().unwrap() ^= 1;
            assert!(unpack(codec, original.len(), corrupt).is_err());
        }
    }
}
#[test]
fn rejected_patches_do_not_change_state() -> Result<()> {
    let d = test_tmp()?;
    let dir = d.path();
    let base = fake_state(dir)?;
    let b = "bb".repeat(32);
    let c = "cc".repeat(32);
    let good = patch(
        dir,
        "one",
        &base,
        &b,
        &[
            (ITEM, "a", b"added"),
            (REDIRECT, "r", b""),
            (DELETE, "z", b""),
        ],
    )?;
    assert!(apply(dir, &good, &c).is_err());
    assert_eq!(state_counts(dir)?, (base.clone(), 0, 1));
    apply(dir, &good, &file_sha256(&good)?)?;
    assert_eq!(state_counts(dir)?, (b.clone(), 3, 2));
    assert!(apply(dir, &good, &file_sha256(&good)?).is_err());
    let malformed = patch(
        dir,
        "two",
        &b,
        &c,
        &[(DELETE, "y", b""), (DELETE, "y", b"")],
    )?;
    // Trusted digest matches these bytes, but the record ordering is invalid.
    assert!(apply(dir, &malformed, &file_sha256(&malformed)?).is_err());
    assert_eq!(state_counts(dir)?, (b.clone(), 3, 2));
    let second = patch(dir, "valid-two", &b, &c, &[(DELETE, "a", b"")])?;
    apply(dir, &second, &file_sha256(&second)?)?;
    assert_eq!(state_counts(dir)?, (c.clone(), 3, 3));
    let backwards = patch(dir, "old", &c, &base, &[])?;
    assert!(apply(dir, &backwards, &file_sha256(&backwards)?).is_err());
    assert_eq!(state_counts(dir)?, (c, 3, 3));
    Ok(())
}
#[test]
fn changed_base_rejected() -> Result<()> {
    let d = test_tmp()?;
    let dir = d.path();
    let a = fake_state(dir)?;
    let p = patch(dir, "p", &a, &"05".repeat(32), &[(ITEM, "a", b"changed")])?;
    fs::write(dir.join("immutable-demo"), b"modified disk image")?;
    assert!(apply(dir, &p, &file_sha256(&p)?).is_err());
    assert_eq!(state_counts(dir)?, (a, 0, 1));
    Ok(())
}
#[test]
fn crash_child_only() {
    let Some(root) = std::env::var_os("FOLIO_TEST_BEFORE_COMMIT") else {
        return;
    };
    let root = PathBuf::from(root);
    let patch = root.join("candidate");
    apply_inner(&root, &patch, &file_sha256(&patch).unwrap(), || {
        process::exit(73)
    })
    .unwrap();
    panic!("child should exit before committing");
}
#[test]
fn abrupt_exit_leaves_previous_edition() -> Result<()> {
    let d = test_tmp()?;
    let dir = d.path();
    let a = fake_state(dir)?;
    let b = "a2".repeat(32);
    let patch = patch(dir, "candidate", &a, &b, &[(ITEM, "item", b"new data")])?;
    // A child runs the real apply path and exits without Drop just before COMMIT.
    let status = Command::new(std::env::current_exe()?)
        .args(["crash_child_only", "--nocapture", "--test-threads=1"])
        .env("FOLIO_TEST_BEFORE_COMMIT", dir)
        .status()?;
    assert_eq!(status.code(), Some(73));
    assert_eq!(state_counts(dir)?, (a, 0, 1));
    apply(dir, &patch, &file_sha256(&patch)?)?;
    assert_eq!(state_counts(dir)?, (b, 1, 2));
    Ok(())
}
#[test]
fn two_real_editions_match_every_visible_entry_and_snapshots_stay_pinned() -> Result<()> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let old = fixtures.join("base.zim");
    let u1 = fixtures.join("update-1.zim");
    let u2 = fixtures.join("update-2.zim");
    let tmp = test_tmp()?;
    let state = tmp.path().join("state");
    init(&old, &state)?;
    let pinned = Reader::open(&state)?;
    let original = pinned.read("guides/shore.html")?;
    for (a, b, label) in [(&old, &u1, "one"), (&u1, &u2, "two")] {
        let patch_file = tmp.path().join(label);
        let expected = publish(a, b, &patch_file)?;
        ensure!(
            patch_file.metadata()?.len() < b.metadata()?.len(),
            "fixture delta should be smaller"
        );
        apply(&state, &patch_file, &expected)?;
        let current = Reader::open(&state)?;
        assert_eq!(current.edition(), file_sha256(b)?);
        let truth = Archive::open(b)?;
        let truth_map: std::collections::BTreeMap<_, _> = index(&truth)?
            .into_iter()
            .map(|e| (e.path.clone(), e))
            .collect();
        let items = current.entries()?;
        assert_eq!(items.len(), truth_map.len());
        for item in items {
            let entry = &truth_map[&item.path];
            assert_eq!(&item.title, &entry.title);
            assert_eq!(classify(&item), classify(entry));
            if matches!(&item.kind, Kind::Item(_)) {
                assert_eq!(current.read(&item.path)?, truth.read(&item.path)?);
            }
        }
        assert!(current.entry("guides/old-pier.html")?.is_none());
        assert_eq!(current.read("start")?, current.read("guides/bridge.html")?);
        assert_eq!(pinned.read("guides/shore.html")?, original);
        assert!(pinned.entry("guides/old-pier.html")?.is_some());
    }
    assert!(publish(&old, &u1, &tmp.path().join("one")).is_err());
    Ok(())
}
#[test]
fn framed_transport_rejects_truncation_concatenation_and_inner_junk() -> Result<()> {
    let d = test_tmp()?;
    let root = d.path();
    let a = fake_state(root)?;
    let b = "db".repeat(32);
    let good = patch(root, "good", &a, &b, &[(ITEM, "note", b"new content")])?;
    let original = fs::read(&good)?;
    let small_empty = zstd::stream::encode_all(&[END][..], 3)?;
    let mut outside = original.clone();
    outside.push(0);
    let mut concat = original.clone();
    concat.extend_from_slice(&small_empty);
    let mut inside = original[..72].to_vec();
    inside.extend_from_slice(&zstd::stream::encode_all(&[END, 1][..], 3)?);
    let mut bad_crc = original.clone();
    *bad_crc.last_mut().unwrap() ^= 1;
    let mut bad_magic = original.clone();
    bad_magic[..8].copy_from_slice(b"FOLIOD01");
    for (i, bad) in [
        original[..original.len() - 1].to_vec(),
        original[..72].to_vec(),
        outside,
        concat,
        inside,
        bad_crc,
        bad_magic,
    ]
    .into_iter()
    .enumerate()
    {
        let path = root.join(format!("invalid-{i}"));
        fs::write(&path, bad)?;
        assert!(
            apply(root, &path, &file_sha256(&path)?).is_err(),
            "unexpectedly accepted corruption case {i}"
        );
        assert_eq!(state_counts(root)?, (a.clone(), 0, 1));
    }
    Ok(())
}

#[test]
fn shared_blocks_preserve_survivors_gc_orphans_and_pin_old_views() -> Result<()> {
    let tmp = test_tmp()?;
    let root = tmp.path();
    let state = root.join("state");
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/base.zim");
    init(&base, &state)?;
    let huge: Vec<_> = (0..BLOCK_SIZE + 53).map(|i| (i % 239) as u8).collect();
    let (b, c, d) = ("bb".repeat(32), "cc".repeat(32), "dd".repeat(32));
    let p1 = patch(
        root,
        "p1",
        &file_sha256(&base)?,
        &b,
        &[
            (ITEM, "tx/a", b"one"),
            (ITEM, "tx/b", b"second"),
            (ITEM, "tx/c", b"\0C"),
            (ITEM, "tx/d", b""),
            (ITEM, "tx/e", &huge),
            (ITEM, "tx/f", b"last"),
        ],
    )?;
    apply(&state, &p1, &file_sha256(&p1)?)?;
    let pinned = Reader::open(&state)?;
    let location = |db: &Connection, key: &str| -> Result<(Option<i64>, usize, usize)> {
        Ok(db.query_row(
            "SELECT block_id,off,len FROM records WHERE path=?1",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?)
    };
    let blocks = |db: &Connection| -> Result<Vec<i64>> {
        let mut stmt = db.prepare("SELECT id FROM blocks ORDER BY id")?;
        let ids = stmt
            .query_map([], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    };
    let id = location(&pinned.db, "tx/a")?.0.unwrap();
    let big_id = location(&pinned.db, "tx/e")?.0.unwrap();
    assert_eq!(location(&pinned.db, "tx/b")?, (Some(id), 3, 6));
    assert_eq!(location(&pinned.db, "tx/c")?, (Some(id), 9, 2));
    assert_eq!(location(&pinned.db, "tx/d")?, (None, 0, 0));
    assert_ne!(big_id, id);
    assert_eq!(blocks(&pinned.db)?.len(), 3);
    assert_eq!(pinned.read("tx/d")?, b"");
    assert_eq!(pinned.read("tx/b")?, b"second");
    assert_eq!(pinned.read("tx/a")?, b"one");
    assert_eq!(pinned.block_cache.borrow().as_ref().unwrap().0, id);
    assert_eq!(pinned.read("tx/e")?, huge);
    assert_eq!(pinned.block_cache.borrow().as_ref().unwrap().0, id);
    let p2 = patch(
        root,
        "p2",
        &b,
        &c,
        &[
            (DELETE, "tx/a", b""),
            (ITEM, "tx/b", b"replacement"),
            (DELETE, "tx/e", b""),
        ],
    )?;
    apply(&state, &p2, &file_sha256(&p2)?)?;
    let updated = Reader::open(&state)?;
    assert!(updated.entry("tx/a")?.is_none());
    assert_eq!(updated.read("tx/c")?, b"\0C");
    assert_eq!(updated.read("tx/b")?, b"replacement");
    assert_eq!(updated.read("tx/f")?, b"last");
    assert!(blocks(&updated.db)?.contains(&id));
    assert!(!blocks(&updated.db)?.contains(&big_id));

    // A wrong trusted digest and a truncated, truthfully hashed frame both
    // leave existing body chunks intact, even when a large block was staged.
    let candidate = patch(
        root,
        "candidate",
        &c,
        &d,
        &[(ITEM, "tx/a", &huge), (DELETE, "tx/c", b"")],
    )?;
    let before = blocks(&updated.db)?;
    assert!(apply(&state, &candidate, &b).is_err());
    let truncated = root.join("truncated");
    let mut bytes = fs::read(&candidate)?;
    bytes.pop();
    fs::write(&truncated, bytes)?;
    assert!(apply(&state, &truncated, &file_sha256(&truncated)?).is_err());
    let retained = Reader::open(&state)?;
    assert_eq!(retained.edition(), c);
    assert_eq!(blocks(&retained.db)?, before);
    assert_eq!(retained.read("tx/c")?, b"\0C");
    apply(&state, &candidate, &file_sha256(&candidate)?)?;
    let latest = Reader::open(&state)?;
    assert_eq!(latest.read("tx/a")?, huge);
    assert!(!blocks(&latest.db)?.contains(&id));
    assert_eq!(pinned.read("tx/f")?, b"last"); // evicts any cached original block
    assert_eq!(pinned.read("tx/a")?, b"one"); // collected in newer DB, still visible here
    assert_eq!(pinned.read("tx/e")?, huge);
    assert_eq!(updated.read("tx/c")?, b"\0C");
    Ok(())
}

#[test]
fn recipes_bounds_checks_and_binary_round_trips() -> Result<()> {
    let old: Vec<u8> = (0..12_000u32)
        .map(|x| (x.wrapping_mul(2_654_435_761) >> 19) as u8)
        .collect();
    let new = [&old[456..1200], b"\0\xffNEW", &old[330..770], &old[8876..]].concat();
    let d = recipe::make(&old, &new).unwrap();
    assert_eq!(recipe::expand(&old, &d)?, new);
    assert!(d.len() < new.len() / 4);
    for bad in [
        d[..d.len() - 1].to_vec(),
        [d.as_slice(), &[99]].concat(),
        {
            let mut v = d.clone();
            v[4] ^= 1;
            v
        },
        {
            let mut v = d.clone();
            v[..4].copy_from_slice(&((recipe::LIMIT + 1) as u32).to_le_bytes());
            v
        },
        {
            let mut v = d[..36].to_vec();
            v.push(0);
            v.extend_from_slice(&u32::MAX.to_le_bytes());
            v.extend_from_slice(&1u32.to_le_bytes());
            v
        },
    ] {
        assert!(recipe::expand(&old, &bad).is_err());
    }
    assert!(recipe::make(&old, b"tiny").is_none());
    assert!(recipe::expand(b"unrelated", &d).is_err());
    Ok(())
}
#[test]
fn v3_migrates_schema2_atomically_and_rebases_without_chaining() -> Result<()> {
    let tmp = test_tmp()?;
    let root = tmp.path();
    let state = root.join("state");
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/base.zim");
    init(&base, &state)?;
    let key = "guides/shore.html";
    let raw = Archive::open(&base)?.read(key)?;
    let sha = file_sha256(&base)?;
    let (b, c, d) = ("ab".repeat(32), "bc".repeat(32), "cd".repeat(32));
    let b_data = [b"stage-1\n", raw.as_slice()].concat();
    let c_data = [b"stage-2 unique ", &b_data[6..]].concat();
    let recipe1 = recipe::make(&raw, &b_data).unwrap();
    let bad_p = root.join("bad_truncated");
    let good = patch(root, "first", &sha, &b, &[(DELTA, key, &recipe1)])?;
    let mut bytes = fs::read(&good)?;
    bytes.pop();
    fs::write(&bad_p, bytes)?;
    assert!(apply(&state, &bad_p, &file_sha256(&bad_p)?).is_err());
    let bad = patch(
        root,
        "wrong",
        &sha,
        &b,
        &[(DELTA, key, &{
            let mut r = recipe1.clone();
            r[9] ^= 42;
            r
        })],
    )?;
    assert!(apply(&state, &bad, &file_sha256(&bad)?).is_err());
    let before = Reader::open(&state)?;
    assert_eq!(before.schema, 2);
    assert_eq!(before.origin(key)?, Some("base"));
    assert_eq!(before.read(key)?, raw);
    apply(&state, &good, &file_sha256(&good)?)?;
    let first = Reader::open(&state)?;
    assert_eq!(first.schema, 3);
    assert_eq!(first.origin(key)?, Some("base-delta"));
    assert_eq!(first.read(key)?, b_data);
    let r2 = recipe::make(&b_data, &c_data).unwrap();
    let second = patch(root, "second", &b, &c, &[(DELTA, key, &r2)])?;
    apply(&state, &second, &file_sha256(&second)?)?;
    let second = Reader::open(&state)?;
    assert_eq!(second.origin(key)?, Some("base-delta"));
    assert_eq!(second.read(key)?, c_data);
    assert_eq!(first.read(key)?, b_data);
    assert_eq!(before.read(key)?, raw);
    // A legacy v2 update after v3 state migration clears any recipe flag.
    let last = patch(root, "third", &c, &d, &[(ITEM, key, b"raw replacement")])?;
    apply(&state, &last, &file_sha256(&last)?)?;
    let now = Reader::open(&state)?;
    assert_eq!(now.origin(key)?, Some("overlay"));
    assert_eq!(now.read(key)?, b"raw replacement");
    assert_eq!(now.origin("absent")?, None);
    Ok(())
}
#[test]
fn delta_against_overlay_only_materializes_without_previous_archive() -> Result<()> {
    let tmp = test_tmp()?;
    let root = tmp.path();
    let state = root.join("state");
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/base.zim");
    init(&base, &state)?;
    let key = "new-note";
    let first = vec![42; 1024];
    let second = [first.as_slice(), b"tail"].concat();
    let (b, c) = ("12".repeat(32), "23".repeat(32));
    let full = patch(
        root,
        "full",
        &file_sha256(&base)?,
        &b,
        &[(ITEM, key, &first)],
    )?;
    apply(&state, &full, &file_sha256(&full)?)?;
    let edits = recipe::make(&first, &second).unwrap();
    let change = patch(root, "delta", &b, &c, &[(DELTA, key, &edits)])?;
    apply(&state, &change, &file_sha256(&change)?)?;
    let r = Reader::open(&state)?;
    assert_eq!(r.read(key)?, second);
    assert_eq!(r.origin(key)?, Some("overlay"));
    Ok(())
}
