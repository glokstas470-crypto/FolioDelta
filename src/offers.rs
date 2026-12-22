//! Canonical small publisher offer: safe to inspect before fetching a patch.
//! A digest from an independent trusted channel authenticates the exact offer.
//! No actions, file paths, URLs or executable fields are accepted in this format.
use crate::core;
use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

const LIMIT: u64 = 2048;
const FIELDS: [&str; 9] = [
    "previous_sha256",
    "target_sha256",
    "patch_sha256",
    "patch_bytes",
    "full_bytes",
    "added",
    "modified",
    "removed",
    "changed_item_bytes",
];

pub(crate) struct Report {
    pub(crate) previous: String,
    pub(crate) target: String,
    pub(crate) full_bytes: u64,
    pub(crate) added: u64,
    pub(crate) modified: u64,
    pub(crate) removed: u64,
    pub(crate) changed_item_bytes: u64,
}
impl Report {
    pub(crate) fn new(previous: String, target: String, full_bytes: u64) -> Self {
        Self {
            previous,
            target,
            full_bytes,
            added: 0,
            modified: 0,
            removed: 0,
            changed_item_bytes: 0,
        }
    }
}
struct Offer {
    r: Report,
    patch: String,
    bytes: u64,
}
fn hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|n| n.is_ascii_digit() || (b'a'..=b'f').contains(&n))
}
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
impl Offer {
    fn encode(&self) -> String {
        let r = &self.r;
        format!("FolioDelta-Offer/1\nprevious_sha256={}\ntarget_sha256={}\npatch_sha256={}\npatch_bytes={}\nfull_bytes={}\nadded={}\nmodified={}\nremoved={}\nchanged_item_bytes={}\n",r.previous,r.target,self.patch,self.bytes,r.full_bytes,r.added,r.modified,r.removed,r.changed_item_bytes)
    }
    fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() <= LIMIT as usize && bytes.is_ascii(),
            "offer too large or not ASCII"
        );
        let input = std::str::from_utf8(bytes)?;
        let mut lines = input.split_terminator('\n');
        ensure!(
            lines.next() == Some("FolioDelta-Offer/1"),
            "unknown offer format"
        );
        let mut v = Vec::new();
        for f in FIELDS {
            let (k, x) = lines
                .next()
                .context("incomplete offer")?
                .split_once('=')
                .context("invalid offer field")?;
            ensure!(
                k == f,
                "missing, reordered, or duplicated offer field: expected {f}"
            );
            v.push(x);
        }
        ensure!(
            lines.next().is_none() && v[..3].iter().all(|s| hex(s)) && v[0] != v[1],
            "invalid offer digest, duplicate edition, or trailing fields"
        );
        let n = |i: usize| -> Result<u64> {
            let s = v[i];
            ensure!(
                !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()),
                "invalid number in offer"
            );
            Ok(s.parse()?)
        };
        let obj = Self {
            r: Report {
                previous: v[0].to_owned(),
                target: v[1].to_owned(),
                full_bytes: n(4)?,
                added: n(5)?,
                modified: n(6)?,
                removed: n(7)?,
                changed_item_bytes: n(8)?,
            },
            patch: v[2].to_owned(),
            bytes: n(3)?,
        };
        let r = &obj.r;
        ensure!(
            obj.bytes > 72
                && r.full_bytes >= 80
                && r.changed_item_bytes <= (64u64 << 30)
                && r.added.saturating_add(r.modified).saturating_add(r.removed) <= 4_000_000
                && (r.added + r.modified != 0 || r.changed_item_bytes == 0),
            "impossible offer sizes or counters"
        );
        ensure!(
            obj.encode().as_bytes() == bytes,
            "noncanonical offer encoding"
        );
        Ok(obj)
    }
}
fn output(p: &Path) -> Result<(PathBuf, PathBuf)> {
    let base = p
        .parent()
        .filter(|x| !x.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .context("output parent directory must exist")?;
    let result = base.join(p.file_name().context("invalid output filename")?);
    match fs::symlink_metadata(&result) {
        Ok(_) => bail!("output already exists: {}", result.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    };
    Ok((base, result))
}
pub fn make(old: &Path, new: &Path, patch: &Path, out: &Path) -> Result<String> {
    let (_, patch) = output(patch)?;
    let (parent, out) = output(out)?;
    ensure!(out != patch, "patch and offer need distinct output paths");
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    let (digest, r) = core::publish_report(old, new, &patch)?;
    let finish = || -> Result<String> {
        let offer = Offer {
            r,
            patch: digest,
            bytes: fs::metadata(&patch)?.len(),
        };
        let encoded = offer.encode();
        Offer::decode(encoded.as_bytes())?;
        temp.write_all(encoded.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(out).map_err(|e| e.error)?;
        Ok(hash(encoded.as_bytes()))
    };
    finish().context(format!(
        "patch was created at {}, but its offer was not published",
        patch.display()
    ))
}
fn inspected(p: &Path, trusted: &str) -> Result<Offer> {
    ensure!(
        trusted.len() == 64 && trusted.bytes().all(|x| x.is_ascii_hexdigit()),
        "expected a trusted 64-character offer SHA-256"
    );
    let f = File::open(p)?;
    ensure!(f.metadata()?.is_file(), "offer must be a regular file");
    let mut b = Vec::new();
    f.take(LIMIT + 1).read_to_end(&mut b)?;
    ensure!(b.len() <= LIMIT as usize, "offer exceeds size limit");
    ensure!(
        hash(&b).eq_ignore_ascii_case(trusted),
        "offer SHA-256 mismatch; do not use its patch or instructions"
    );
    Offer::decode(&b)
}
fn transfer_fit(bytes: u64, free: Option<u64>) -> &'static str {
    match free {
        Some(available) if available < bytes => "insufficient",
        Some(_) => "fits-bytes-only",
        None => "unknown",
    }
}
fn advice(
    status: &str,
    patch: u64,
    full: u64,
    free: Option<u64>,
    reserve: Option<u128>,
) -> &'static str {
    if status == "already-installed" {
        return "Эта версия уже установлена. Ничего скачивать не нужно.";
    }
    if status != "ready" {
        return "Патч не подходит: нужна указанная предыдущая версия. Выберите промежуточное обновление или отдельный полный ZIM.";
    }
    let Some(available) = free else {
        return "Свободное место измерить не удалось. Проверьте том библиотеки и папку загрузки до скачивания; установка здесь не проверена.";
    };
    if available < patch {
        return if available >= full {
            "На этом томе даже файл патча не помещается. Полный ZIM меньше и по длине помещается отдельно; проверьте запас и откройте его вместо apply."
        } else {
            "На этом томе даже файл патча не помещается. Не скачивайте его сюда: освободите место либо используйте другой диск. Для apply место всё равно нужно в библиотеке."
        };
    }
    if patch >= full {
        return "Полный ZIM не больше патча. Проще открыть новый архив отдельно; прежняя библиотека останется на месте.";
    }
    if reserve.is_some_and(|n| u128::from(available) < n) {
        return if available >= full {
            "Патч по длине помещается, но свободного места меньше рекомендованного запаса на apply. До обновления освободите место; по длине отдельно помещается и полный ZIM, которому не нужна эта транзакция."
        } else {
            "Патч по длине помещается, но свободного места меньше рекомендованного запаса на apply. Освободите место на томе библиотеки до установки либо откройте полный ZIM на другом диске."
        };
    }
    "Версия подходит. Получите патч у издателя по HTTPS или на носителе. Для fetch и apply используйте patch_sha256 выше, не хеш предложения. Совпадение размеров не гарантирует место для установки."
}
pub fn plan(state: &Path, offer: &Path, trusted: &str) -> Result<String> {
    let o = inspected(offer, trusted)?;
    let (_, base, head) = core::stored_base(state)?;
    let r = &o.r;
    let status = if head == r.target {
        "already-installed"
    } else if head == r.previous {
        "ready"
    } else {
        "wrong-previous-edition"
    };
    let saving = i128::from(r.full_bytes) - i128::from(o.bytes);
    let mut s=format!("План обновления (только просмотр; файлы издания не изменены)\nstatus={status}\nbase_sha256={base}\ncurrent_sha256={head}\nprevious_sha256={}\ntarget_sha256={}\npatch_sha256={}\npatch_bytes={}\nfull_bytes={}\ntransfer_saving_bytes={saving}\nadded={}\nmodified={}\nremoved={}\nchanged_item_bytes={}\n",r.previous,r.target,o.patch,o.bytes,r.full_bytes,r.added,r.modified,r.removed,r.changed_item_bytes);
    // The state and sidecar can be on different volumes. A disk-space snapshot
    // is not a reservation. Include the existing overlay since WAL can temporarily
    // retain pages from it. Per-record page and journal headroom is an advisory
    // operational policy, not a proof about filesystem allocation.
    let overlay_bytes = [
        "overlay.sqlite3",
        "overlay.sqlite3-wal",
        "overlay.sqlite3-shm",
    ]
    .iter()
    .try_fold(0u64, |sum, name| match fs::metadata(state.join(name)) {
        Ok(m) => Ok(sum.saturating_add(m.len())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(sum),
        Err(e) => Err(e),
    });
    let free = fs2::available_space(state).ok();
    match free {
        Some(space) => s.push_str(&format!("state_volume_free_bytes={space}\n")),
        None => s.push_str("state_volume_free_bytes=unknown\n"),
    }
    s.push_str(&format!(
        "transfer_fit_same_volume={}\nfull_transfer_fit_same_volume={}\n",
        transfer_fit(o.bytes, free),
        transfer_fit(r.full_bytes, free)
    ));
    let reserve = overlay_bytes.ok().map(|overlay| {
        let n = u128::from(r.added + r.modified + r.removed);
        let advisory = u128::from(o.bytes)
            + 2 * (u128::from(overlay) + u128::from(r.changed_item_bytes))
            + 8192 * n
            + 8 * 1024 * 1024;
        s.push_str(&format!(
            "existing_overlay_file_bytes={overlay}\nadvisory_same_disk_free_bytes={advisory}\n"
        ));
        advisory
    });
    s.push_str(advice(status, o.bytes, r.full_bytes, free, reserve));
    s.push('\n');
    s.push_str("Место: patch_bytes — точная длина загрузки без накладных расходов. При докачке на том же диске .part становится готовым файлом, вторая полная копия не нужна. full_bytes — длина альтернативного ZIM, если оставить старый. Свободное место показано только для тома библиотеки, не для другой папки загрузок.\n");
    s.push_str("changed_item_bytes — суммарный несжатый размер добавленных и изменённых материалов; это не размер базы после установки. Для apply отдельно нужен запас под SQLite и журнал WAL; параллельное чтение может продлить жизнь журнала. Пик может оказаться больше даже полного ZIM. advisory_same_disk_free_bytes — ориентир, не предел и не гарантия: патч + 2 × (существующий overlay + изменённые несжатые данные) + 8 КиБ на операцию + 8 МиБ запаса. Поисковый индекс необязателен и потребует отдельного места.\n");
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join(name)
    }
    #[test]
    fn offer_roundtrip_before_download_already_installed_and_wrong_head() {
        let t = tempfile::tempdir().unwrap();
        let state = t.path().join("state");
        let patch = t.path().join("one.patch");
        let offer = t.path().join("offer");
        core::init(&fixture("base.zim"), &state).unwrap();
        let trusted = make(
            &fixture("base.zim"),
            &fixture("update-1.zim"),
            &patch,
            &offer,
        )
        .unwrap();
        let first = plan(&state, &offer, &trusted).unwrap();
        let o = inspected(&offer, &trusted).unwrap();
        assert!(first.contains("status=ready\n"));
        assert_eq!(o.r.added, 1);
        assert_eq!(o.r.removed, 1);
        assert!(o.r.modified >= 1);
        assert_eq!(o.bytes, fs::metadata(&patch).unwrap().len());
        assert_eq!(
            o.r.full_bytes,
            fs::metadata(fixture("update-1.zim")).unwrap().len()
        );
        assert_eq!(o.patch, core::file_sha256(&patch).unwrap());
        core::apply(&state, &patch, &o.patch).unwrap();
        assert!(plan(&state, &offer, &trusted)
            .unwrap()
            .contains("status=already-installed\n"));
        let other = t.path().join("other");
        core::init(&fixture("update-2.zim"), &other).unwrap();
        assert!(plan(&other, &offer, &trusted)
            .unwrap()
            .contains("status=wrong-previous-edition\n"));
        fs::remove_file(&patch).unwrap();
        assert!(plan(&state, &offer, &trusted).is_ok());
        assert!(plan(&state, &offer, &"0".repeat(64)).is_err());
        fs::write(&offer, vec![b'x'; LIMIT as usize + 2]).unwrap();
        assert!(inspected(&offer, &trusted).is_err());
    }
    #[test]
    fn space_advice_considers_wire_and_install_separately() {
        assert_eq!(transfer_fit(50, Some(49)), "insufficient");
        assert_eq!(transfer_fit(50, Some(50)), "fits-bytes-only");
        assert_eq!(transfer_fit(50, None), "unknown");
        assert!(advice("ready", 20, 40, Some(10), Some(100)).contains("Не скачивайте его сюда"));
        assert!(advice("ready", 20, 10, Some(11), Some(100)).contains("Полный ZIM меньше"));
        assert!(advice("ready", 20, 40, Some(20), Some(100)).contains("другом диске"));
        assert!(advice("ready", 20, 40, Some(50), Some(100)).contains("отдельно помещается"));
        assert!(advice("ready", 20, 40, None, Some(100)).contains("измерить не удалось"));
        assert!(
            advice("already-installed", 20, 40, Some(0), Some(100)).contains("Ничего скачивать")
        );
    }
    #[test]
    fn rejects_duplicate_unknown_invalid_or_noncanonical_fields() {
        let mut r = Report::new("0".repeat(64), "1".repeat(64), 1234);
        r.modified = 2;
        let s = Offer {
            r,
            patch: "2".repeat(64),
            bytes: 234,
        }
        .encode();
        for bad in [
            s.replace("added=0", "extra=0"),
            s.replace("added=0", "removed=0"),
            s.replace("added=0", "added=-1"),
            s.replace("added=0", "added=01"),
            s.clone() + "url=https://example.invalid\n",
            s.replace("modified=2", "modified=4000001"),
            s.trim_end().to_string(),
        ] {
            assert!(Offer::decode(bad.as_bytes()).is_err());
        }
    }
}
