//! Optional, user-initiated transport. Only downloads a file; never applies it.
//! The caller supplies an expected SHA-256 obtained via an independent trusted channel.
//! curl is invoked directly, not through a shell. No credentials or custom certificates
//! are bundled. The default platform trust / proxy configuration is respected.
use anyhow::{bail, ensure, Context, Result};
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempPath;

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}
fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}
fn check_url(url: &str) -> Result<()> {
    let rest = url
        .strip_prefix("https://")
        .context("fetch requires an https:// URL")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    ensure!(
        !host.is_empty()
            && !host.contains('@')
            && !url.contains('\\')
            && !url.chars().any(|c| c.is_control() || c.is_whitespace()),
        "invalid HTTPS URL (embedded credentials are not accepted)"
    );
    Ok(())
}

fn curl_fetch(url: &str, partial: &Path) -> Result<Option<i32>> {
    // --disable MUST be first: don't load a user's .curlrc (which may alter TLS,
    // redirects or write paths). --globoff means a URL always denotes ONE file.
    let status = Command::new("curl")
        .args([
            "--disable",
            "--globoff",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-redirs",
            "5",
            "--connect-timeout",
            "20",
            "--continue-at",
            "-",
            "--output",
        ])
        .arg(partial)
        .args(["--url", url])
        .status()
        .context("could not start system curl; install curl or obtain the patch file separately")?;
    Ok(status.code())
}

pub fn fetch(url: &str, out: &Path, expected: &str) -> Result<()> {
    fetch_with(url, out, expected, curl_fetch)?;
    eprintln!(
        "Verified patch saved to {}. It has not been applied.",
        out.display()
    );
    Ok(())
}

fn fetch_with(
    url: &str,
    out: &Path,
    expected: &str,
    transfer: impl FnOnce(&str, &Path) -> Result<Option<i32>>,
) -> Result<()> {
    check_url(url)?;
    ensure!(
        expected.len() == 64 && expected.bytes().all(|c| c.is_ascii_hexdigit()),
        "expected a trusted 64-character SHA-256 digest"
    );
    let expected = expected.to_ascii_lowercase();
    ensure!(out.file_name().is_some(), "missing output filename");
    ensure!(
        !exists(out)?,
        "output already exists; refusing to overwrite {}",
        out.display()
    );
    let partial = sibling(out, ".part");
    let info = sibling(out, ".part.info");
    // The owner controls this directory. Never follow a pre-existing symlink or
    // appropriate an unrelated .part file. The file lock dies if the process does.
    if exists(&info)? {
        ensure!(
            fs::symlink_metadata(&info)?.is_file(),
            "invalid resume metadata file"
        );
    }
    let make = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&info);
    let (mut guard, fresh) = match make {
        Ok(f) => (f, true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (
            OpenOptions::new().read(true).write(true).open(&info)?,
            false,
        ),
        Err(e) => {
            return Err(e).context("could not create resume metadata in destination directory")
        }
    };
    guard
        .try_lock()
        .context("another fetch holds this destination; try again when it finishes")?;
    ensure!(
        !exists(out)?,
        "output already exists; refusing to overwrite {}",
        out.display()
    );
    let have_part = exists(&partial)?;
    if have_part {
        ensure!(
            fs::symlink_metadata(&partial)?.is_file(),
            "partial download is not a regular file"
        );
        if fresh {
            drop(guard);
            let _ = fs::remove_file(&info);
            bail!(
                "unrelated partial file {} exists; choose another output path",
                partial.display()
            );
        }
    }
    let marker = format!("FolioDelta fetch v1\n{expected}\n");
    if !fresh {
        ensure!(
            guard.metadata()?.len() <= 128,
            "unrecognized resume metadata; use a new output path"
        );
        let mut old = String::new();
        guard.read_to_string(&mut old)?;
        ensure!(old == marker, "partial data belongs to another digest or metadata is invalid; choose a new output path or remove both {} and {}",partial.display(),info.display());
    } else {
        guard.write_all(marker.as_bytes())?;
        guard.sync_all()?;
    }
    // A transfer can have downloaded every byte before a crash. In that case
    // publish after verifying, without another request or a spurious HTTP 416.
    let already_complete = have_part && crate::core::file_sha256(&partial)? == expected;
    if !already_complete {
        let code = transfer(url, &partial)?;
        match code {
            Some(0) => {}
            Some(33) | Some(36) => bail!("server did not accept a byte-range resume; partial preserved. For a full restart choose a new output path or remove {} and {}",partial.display(),info.display()),
            Some(22) => bail!("HTTP request rejected (including unavailable ranges); partial preserved. Check the URL; retry or use a new output path."),
            Some(c) => bail!("transfer incomplete (curl exit {c}); final file not published. Rerun the same fetch with the same digest to resume."),
            None => bail!("transfer interrupted; rerun the same fetch to resume"),
        }
        let actual =
            crate::core::file_sha256(&partial).context("curl did not produce a completed file")?;
        ensure!(actual == expected,
                "SHA-256 mismatch: expected {expected}, got {actual}; nothing published or applied. Check the trusted digest and URL. For a fresh download choose a new output path or remove {} and {}",partial.display(),info.display());
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(&partial)?
        .sync_all()?;
    // Uses rename-with-no-replace where available; a same-directory atomic
    // link/rename fallback otherwise. Retain the verified .part on any failure.
    let mut temp = TempPath::try_from_path(&partial)?;
    temp.disable_cleanup(true);
    temp.persist_noclobber(out)
        .map_err(|e| e.error)
        .context("could not publish verified download without overwriting an existing file")?;
    drop(guard);
    if let Err(e) = fs::remove_file(&info) {
        eprintln!(
            "Patch is verified; leftover resume metadata at {}: {e}",
            info.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    fn hash(b: &[u8]) -> String {
        format!("{:x}", Sha256::digest(b))
    }
    #[test]
    fn interrupted_then_resumed_download_publishes_verified_bytes_only() {
        let d = tempfile::tempdir().unwrap();
        let output = d.path().join("edition.patch");
        let local = d.path().join("source.zim");
        fs::write(&local, b"immutable base").unwrap();
        let bytes = b"0123456789abcdefghijklmnopqrstuvwxyz";
        let digest = hash(bytes);
        let url = "https://example.test/edition.patch";
        assert!(fetch_with(url, &output, &digest, |_, p| {
            fs::write(p, &bytes[..11])?;
            Ok(Some(18))
        })
        .is_err());
        assert!(!output.exists());
        assert_eq!(fs::read(sibling(&output, ".part")).unwrap(), &bytes[..11]);
        fetch_with(url, &output, &digest, |_, p| {
            let n = fs::metadata(p)?.len() as usize;
            assert_eq!(n, 11);
            OpenOptions::new()
                .append(true)
                .open(p)?
                .write_all(&bytes[n..])?;
            Ok(Some(0))
        })
        .unwrap();
        assert_eq!(fs::read(&output).unwrap(), bytes);
        assert!(!sibling(&output, ".part").exists());
        assert_eq!(fs::read(local).unwrap(), b"immutable base");
        assert!(fetch_with(url, &output, &digest, |_, _| panic!("must not overwrite")).is_err());
    }
    #[test]
    fn range_rejection_preserves_partial_and_complete_partial_is_published_offline() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("demo.patch");
        let url = "https://example.test/demo";
        let bytes = b"complete archive delta";
        let digest = hash(bytes);
        let partial = sibling(&out, ".part");
        fetch_with(url, &out, &digest, |_, p| {
            fs::write(p, &bytes[..6])?;
            Ok(Some(18))
        })
        .unwrap_err();
        let err = fetch_with(url, &out, &digest, |_, _| Ok(Some(33))).unwrap_err();
        assert!(err.to_string().contains("byte-range"));
        assert_eq!(fs::read(&partial).unwrap(), &bytes[..6]);
        assert!(!out.exists());
        // Prior run finished downloading before it could commit the final file.
        fs::write(&partial, bytes).unwrap();
        fetch_with(url, &out, &digest, |_, _| {
            panic!("verified partial needs no request")
        })
        .unwrap();
        assert_eq!(fs::read(&out).unwrap(), bytes);
        assert!(!partial.exists());
        assert!(!sibling(&out, ".part.info").exists());
    }
    #[test]
    fn bad_digest_or_unrelated_partial_does_not_replace_output() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("test.patch");
        let url = "https://example.test/test.patch";
        let err = fetch_with(url, &out, &hash(b"right"), |_, p| {
            fs::write(p, b"wrong")?;
            Ok(Some(0))
        })
        .unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"));
        assert!(!out.exists());
        assert!(fetch_with(url, &out, &hash(b"other"), |_, _| panic!("must not fetch")).is_err());
        assert!(
            fetch_with("http://example.test/p", &out, &hash(b"x"), |_, _| panic!(
                "must not fetch"
            ))
            .is_err()
        );
        let other = d.path().join("other.patch");
        fs::write(sibling(&other, ".part"), b"mine").unwrap();
        assert!(fetch_with(url, &other, &hash(b"x"), |_, _| panic!(
            "must leave unrelated file"
        ))
        .is_err());
        assert_eq!(fs::read(sibling(&other, ".part")).unwrap(), b"mine");
    }
}
