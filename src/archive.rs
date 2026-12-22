//! Read-only view of a single modern openZIM file. The `zim` crate handles the
//! header, directory and namespace index. We cap cluster decompression ourselves:
//! a per-article limit *after* decompressing an entire cluster is not sufficient.
//! No ZIM entry path is ever joined to a host filesystem path.
use anyhow::{bail, ensure, Context, Result};
use std::{io::Read, path::Path, sync::Mutex};
use zim::{MimeType, Namespace, Target, Zim};

const MAX_ITEM: u64 = 256 << 20;
const MAX_CLUSTER: u64 = 64 << 20;
const MAX_ENTRIES: u32 = 2_000_000;
const MAX_DIRECTORY_HEAP: usize = 256 << 20;
const MAX_HOPS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub title: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Item(String),
    Redirect(String),
}

pub struct Archive {
    zim: Zim,
    cache: Mutex<Option<(u32, Vec<u8>)>>,
}

impl std::fmt::Debug for Archive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Archive")
            .field("path", &self.zim.file_path)
            .finish()
    }
}

// Paths are opaque UTF-8 ZIM keys (including spaces, percent signs and Unicode),
// not URL-decoded filesystem names. Reject traversal and ambiguous absolute keys.
fn check_key(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty()
            && !path.contains('\\')
            && !path.chars().any(char::is_control)
            && !path.starts_with('/')
            && !path.split('/').any(|p| p == "." || p == ".."),
        "invalid ZIM content path"
    );
    Ok(())
}

impl Archive {
    pub fn open(path: &Path) -> Result<Archive> {
        ensure!(
            path.is_file() && path.extension().is_none_or(|v| v != "zimaa"),
            "expected a regular, single-part ZIM file at {}",
            path.display()
        );
        let zim = Zim::new(path).with_context(|| format!("open ZIM {}", path.display()))?;
        ensure!(
            zim.header.version_major == 6 && zim.header.version_minor >= 1,
            "only modern single-part ZIM 6.1+ content namespaces are supported"
        );
        Ok(Self {
            zim,
            cache: Mutex::new(None),
        })
    }

    pub fn entries(&self) -> Result<Vec<Entry>> {
        let range = self.zim.namespace_range(Namespace::UserContent)?;
        ensure!(
            range.end - range.start <= MAX_ENTRIES,
            "this version supports at most {MAX_ENTRIES} content entries"
        );
        let mut used = (range.len())
            .checked_mul(std::mem::size_of::<Entry>())
            .context("directory size")?;
        ensure!(
            used <= MAX_DIRECTORY_HEAP,
            "ZIM directory exceeds memory budget"
        );
        let mut result = Vec::<Entry>::with_capacity(range.len());
        for index in range {
            let d = self.zim.get_by_url_index(index)?;
            ensure!(
                d.namespace == Namespace::UserContent,
                "mixed namespaces in content index"
            );
            check_key(&d.url)?;
            if let Some(last) = result.last() {
                ensure!(
                    last.path < d.url,
                    "content directory contains duplicate or unordered keys"
                );
            }
            let title = if d.title.is_empty() {
                d.url.clone()
            } else {
                d.title
            };
            let kind = match (d.target, d.mime_type) {
                (Some(Target::Cluster(c, _)), MimeType::Type(mime)) => {
                    ensure!(
                        c < self.zim.header.cluster_count && !mime.is_empty(),
                        "invalid item metadata"
                    );
                    Kind::Item(mime)
                }
                (Some(Target::Redirect(i)), MimeType::Redirect) => {
                    let target = self.zim.get_by_url_index(i)?;
                    ensure!(
                        target.namespace == Namespace::UserContent,
                        "redirect leaves content namespace"
                    );
                    check_key(&target.url)?;
                    Kind::Redirect(target.url)
                }
                _ => bail!("unsupported content record at {}", d.url),
            };
            let extra = match &kind {
                Kind::Item(s) | Kind::Redirect(s) => s.capacity(),
            };
            used = used
                .checked_add(d.url.capacity() + title.capacity() + extra)
                .context("directory size")?;
            ensure!(
                used <= MAX_DIRECTORY_HEAP,
                "ZIM directory exceeds memory budget"
            );
            result.push(Entry {
                path: d.url,
                title,
                kind,
            });
        }
        Ok(result)
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        check_key(path)?;
        let mut item = self
            .zim
            .get_by_path(Namespace::UserContent, path)?
            .with_context(|| format!("content entry not found: {path}"))?;
        for _ in 0..=MAX_HOPS {
            match item.target {
                Some(Target::Cluster(cluster, blob)) => {
                    return self.read_blob(cluster, blob).with_context(|| {
                        format!("reading {path} (cluster {cluster}, blob {blob})")
                    })
                }
                Some(Target::Redirect(next)) => {
                    item = self.zim.get_by_url_index(next)?;
                    ensure!(
                        item.namespace == Namespace::UserContent,
                        "redirect leaves content namespace"
                    );
                    check_key(&item.url)?;
                }
                None => bail!("entry has no content"),
            }
        }
        bail!("redirect loop or more than {MAX_HOPS} hops")
    }

    fn cluster_offset(&self, id: u32) -> Result<u64> {
        ensure!(
            id < self.zim.header.cluster_count,
            "cluster index out of range"
        );
        let pos = self
            .zim
            .header
            .cluster_ptr_pos
            .checked_add(u64::from(id) * 8)
            .context("cluster pointer")?;
        let b = self.zim.store.slice(pos, 8)?;
        Ok(u64::from_le_bytes(b.as_ref().try_into()?))
    }

    fn read_blob(&self, cluster: u32, index: u32) -> Result<Vec<u8>> {
        let start = self.cluster_offset(cluster)?;
        let end = if cluster + 1 < self.zim.header.cluster_count {
            self.cluster_offset(cluster + 1)?
        } else {
            self.zim.header.checksum_pos
        };
        ensure!(
            start < end && end <= self.zim.header.checksum_pos && end <= self.zim.store.len(),
            "invalid cluster span"
        );
        let header = self.zim.store.slice(start, 1)?[0];
        ensure!(header & 0xe0 == 0, "unsupported cluster flags");
        let width = if header & 0x10 != 0 { 8usize } else { 4usize };
        let body = start + 1;
        match header & 15 {
            0 | 1 => {
                // Uncompressed media/index clusters may be many GB. Store::slice borrows
                // from the single mapping; only the requested output bytes get copied.
                let bytes = self.zim.store.slice(body, end - body)?;
                blob(bytes.as_ref(), width, index)
            }
            5 => {
                let mut cache = self
                    .cache
                    .lock()
                    .map_err(|_| anyhow::anyhow!("cluster cache unavailable"))?;
                if !matches!(&*cache, Some((id,_)) if *id == cluster) {
                    *cache = None;
                    let mut decoder =
                        zstd::stream::read::Decoder::new(self.zim.store.reader(body, end))?
                            .single_frame();
                    decoder.window_log_max(26)?;
                    let mut out = Vec::new();
                    let mut scratch = [0u8; 32 * 1024];
                    loop {
                        let n = decoder.read(&mut scratch)?;
                        if n == 0 {
                            break;
                        }
                        ensure!(
                            (out.len() + n) as u64 <= MAX_CLUSTER,
                            "decompressed cluster exceeds 64 MiB"
                        );
                        out.extend_from_slice(&scratch[..n]);
                    }
                    *cache = Some((cluster, out));
                }
                let (_, bytes) = cache.as_ref().context("missing cluster cache")?;
                blob(bytes, width, index)
            }
            id => bail!("unsupported cluster compression {id}; expected raw or Zstandard"),
        }
    }
}

fn blob(bytes: &[u8], width: usize, index: u32) -> Result<Vec<u8>> {
    let get = |i: u64| -> Result<u64> {
        let from = usize::try_from(i.checked_mul(width as u64).context("blob table size")?)?;
        let to = from.checked_add(width).context("blob pointer overflow")?;
        let slice = bytes.get(from..to).context("truncated blob table")?;
        Ok(if width == 4 {
            u64::from(u32::from_le_bytes(slice.try_into()?))
        } else {
            u64::from_le_bytes(slice.try_into()?)
        })
    };
    let table_size = get(0)?;
    ensure!(
        table_size.is_multiple_of(width as u64)
            && table_size <= bytes.len() as u64
            && u64::from(index) + 1 < table_size / width as u64,
        "invalid blob table or index"
    );
    let a = get(u64::from(index))?;
    let b = get(u64::from(index) + 1)?;
    ensure!(
        table_size <= a && a <= b && b <= bytes.len() as u64,
        "invalid blob boundaries"
    );
    ensure!(b - a <= MAX_ITEM, "item exceeds 256 MiB limit");
    Ok(bytes[usize::try_from(a)?..usize::try_from(b)?].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(name: &str) -> Archive {
        Archive::open(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures")
                .join(name),
        )
        .unwrap()
    }
    #[test]
    fn reads_official_libzim_generated_content_namespace() {
        let a = fixture("base.zim");
        assert_eq!(a.entries().unwrap().len(), 151);
        assert_eq!(
            a.read("start").unwrap(),
            a.read("guides/shore.html").unwrap()
        );
        assert!(String::from_utf8(a.read("guides/озеро.html").unwrap())
            .unwrap()
            .contains("озера"));
        assert_eq!(
            &a.read("assets/map.png").unwrap()[..8],
            b"\x89PNG\r\n\x1a\n"
        );
        assert!(a.read("../guides/shore.html").is_err());
        assert!(a.read("M/Title").is_err());
    }
    #[test]
    fn official_snapshots_have_changed_added_removed_and_redirect() {
        let a = fixture("base.zim");
        let b = fixture("update-1.zim");
        let c = fixture("update-2.zim");
        assert_ne!(
            a.read("guides/shore.html").unwrap(),
            b.read("guides/shore.html").unwrap()
        );
        assert!(b.read("guides/old-pier.html").is_err());
        assert!(a.read("guides/old-pier.html").is_ok());
        assert_eq!(
            b.read("start").unwrap(),
            b.read("guides/bridge.html").unwrap()
        );
        assert!(b.read("guides/lagoon.html").is_err());
        assert!(c.read("guides/lagoon.html").is_ok());
        assert_eq!(
            a.read("assets/map.png").unwrap(),
            c.read("assets/map.png").unwrap()
        );
    }
}

#[cfg(test)]
mod external_oracle {
    use super::*;
    use sha2::{Digest, Sha256};
    fn part(h: &mut Sha256, bytes: &[u8]) {
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    }
    // Expected digest is from official python-libzim 4.1.0's iter_by_path():
    // length-prefixed path, displayed title, kind, direct target or MIME + payload.
    // Source: openzim/zim-testing-suite/data/nons/wikipedia_en_climate_change_mini_2024-06.zim
    #[test]
    #[ignore = "set FOLIO_CLIMATE_ZIM to the external openZIM test fixture; no network at test time"]
    fn every_content_entry_matches_reference_libzim() {
        let path = std::env::var_os("FOLIO_CLIMATE_ZIM").expect("set FOLIO_CLIMATE_ZIM");
        let a = Archive::open(Path::new(&path)).unwrap();
        let entries = a.entries().unwrap();
        assert_eq!(entries.len(), 20551);
        let mut h = Sha256::new();
        for e in entries {
            part(&mut h, e.path.as_bytes());
            part(&mut h, e.title.as_bytes());
            match e.kind {
                Kind::Redirect(target) => {
                    part(&mut h, b"R");
                    part(&mut h, target.as_bytes());
                }
                Kind::Item(mime) => {
                    part(&mut h, b"I");
                    part(&mut h, mime.as_bytes());
                    part(&mut h, &a.read(&e.path).unwrap());
                }
            }
        }
        assert_eq!(
            format!("{:x}", h.finalize()),
            "1ea2e1821e6ec78e252cd150c795ccc15ad9cc5e69c8a6871a19748d8e5dd80b"
        );
    }
}
