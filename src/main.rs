//! FolioDelta command line. Commands deliberately share one effective-reader API.
mod archive;
mod core;
mod library;
mod offers;
mod reader_text;
mod search;
mod transfer;
mod web;
use crate::archive::{Entry, Kind};
use crate::core::Reader;
use crate::reader_text::{is_article, normalized};
use crate::search::{Index, Mode};
use anyhow::{bail, Context, Result};
use std::io::{self, Write};
use std::path::Path;

const HELP: &str = "FolioDelta — автономная библиотека ZIM с обновлениями

  foliodelta open-zim BASE.zim [--open]  Открыть книгу в личной библиотеке
  foliodelta library-state BASE.zim       Показать каталог состояния книги
  foliodelta init BASE.zim STATE          Подключить исходный архив (без изменения ZIM)
  foliodelta publish OLD.zim NEW.zim PATCH  Собрать обновление и вывести SHA-256
  foliodelta offer OLD.zim NEW.zim PATCH OFFER  Описать варианты обновления
  foliodelta plan STATE OFFER TRUSTED_OFFER_SHA256  Сравнить варианты для этой книги
  foliodelta fetch HTTPS_URL PATCH TRUSTED_SHA256  Скачать обновление с продолжением
  foliodelta apply STATE PATCH SHA256     Проверить и применить обновление
  foliodelta status STATE                Показать SHA-256 издания и число записей
  foliodelta list STATE                  Записи текущей версии: путь и заголовок
  foliodelta read STATE PATH             Вывести исходные байты, учитывая переходы
  foliodelta unindex STATE               Удалить только локальный поисковый индекс
  foliodelta index STATE [--rebuild]    Собрать необязательный поисковый индекс
  foliodelta search STATE QUERY [--titles] Искать везде или только в заголовках
  foliodelta serve STATE [PORT] [--open] Локальный сайт (порт по умолчанию: 8787)

Порт 0 выбирает свободный порт, --open запускает браузер. Для остановки: Ctrl+C.";
pub fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
pub fn title(e: &Entry) -> &str {
    if e.title.trim().is_empty() {
        &e.path
    } else {
        &e.title
    }
}
pub fn browsable(e: &Entry) -> bool {
    match &e.kind {
        Kind::Redirect(_) => true,
        Kind::Item(m) => is_article(m),
    }
}
pub enum SearchHit {
    No,
    Yes(String),
    TooLarge,
}
pub fn needle(s: &str) -> Result<String> {
    let q = normalized(s).to_lowercase();
    if q.is_empty() || q.len() > 512 {
        bail!("Введите запрос длиной от 1 до 512 байт UTF-8.");
    }
    Ok(q)
}
/// Both search scopes use the same title semantics, including a path fallback.
pub fn title_match(e: &Entry, q: &str) -> bool {
    normalized(title(e)).to_lowercase().contains(q)
}
pub fn search_item(r: &Reader, e: &Entry, q: &str) -> Result<SearchHit> {
    if !browsable(e) {
        return Ok(SearchHit::No);
    }
    if title_match(e, q) {
        return Ok(SearchHit::Yes(String::new()));
    }
    let Some(text) = search::body(r, e)? else {
        return Ok(SearchHit::TooLarge);
    };
    let folded = text.to_lowercase();
    let Some(byte) = folded.find(q) else {
        return Ok(SearchHit::No);
    };
    // Lowercasing can change UTF-8 length, so do not index the original with
    // an offset from the folded string.
    let pos = folded[..byte].chars().count().min(text.chars().count());
    let start = pos.saturating_sub(42);
    let mut excerpt = text.chars().skip(start).take(135).collect::<String>();
    if start > 0 {
        excerpt.insert(0, '…');
    }
    if text.chars().count() > start + 135 {
        excerpt.push('…');
    }
    Ok(SearchHit::Yes(excerpt))
}
fn run() -> Result<()> {
    // Unlike std::print!/println!, an early-closing pipeline is an ordinary
    // io::Error and goes through main's BrokenPipe handling instead of panicking.
    macro_rules! outln { ($($arg:tt)*) => {{ writeln!(io::stdout().lock(), $($arg)*)? }}; }
    macro_rules! out { ($($arg:tt)*) => {{ write!(io::stdout().lock(), $($arg)*)? }}; }
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|s| {
            s.into_string()
                .map_err(|_| anyhow::anyhow!("Arguments must be valid UTF-8."))
        })
        .collect::<Result<_>>()?;
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        [] | ["help"] | ["--help"] | ["-h"] => {
            outln!("{HELP}");
        }
        ["--version"] | ["-V"] => outln!("foliodelta {}", env!("CARGO_PKG_VERSION")),
        ["library-state", base] => outln!("{}", library::state_for(Path::new(base))?.display()),
        ["open-zim", base] | ["open-zim", base, "--open"] => {
            let (state, reader) = library::open_for(Path::new(base))?;
            web::serve_reader(&state, 0, a.len() == 3, reader)?;
        }
        ["init", base, state] => {
            core::init(Path::new(base), Path::new(state))?;
        }
        ["publish", old, new, out] => {
            let hash = core::publish(Path::new(old), Path::new(new), Path::new(out))?;
            outln!("{hash}");
            if let (Ok(patch), Ok(full)) = (std::fs::metadata(out), std::fs::metadata(new)) {
                let (p, z) = (patch.len(), full.len());
                if z > 0 {
                    eprintln!("Размер обновления: {p} байт; новый ZIM: {z} байт. Обновление составляет {:.1}% от полного архива.",100.0*(p as f64)/(z as f64));
                }
                if p >= z {
                    eprintln!("Для этой версии лучше распространять полный архив: обновление не меньше нового ZIM.");
                }
            }
        }
        ["status", state] => {
            let r = Reader::open(Path::new(state))?;
            outln!("edition_sha256={}", r.edition());
            outln!("entries={}", r.entries()?.len());
            let state = Path::new(state);
            let mode = Index::inspect(state, r.edition());
            outln!("search_index={}", mode.label());
            outln!("search_index_bytes={}", search::bytes(state));
            if let Mode::Ready(idx) = mode {
                outln!(
                    "search_index_documents={}\nsearch_index_oversized={}",
                    idx.meta.docs,
                    idx.meta.oversized
                );
            }
        }
        ["index", state] | ["index", state, "--rebuild"] => {
            let state = Path::new(state);
            let (m, changed) = search::build(state, a.len() == 3)?;
            outln!("search_index=ready\nsearch_index_rebuilt={changed}\nsearch_index_documents={}\nsearch_index_oversized={}\nsearch_index_bytes={}\nedition_sha256={}",m.docs,m.oversized,search::bytes(state),m.edition);
        }
        ["offer", old, new, patch, out] => outln!(
            "{}",
            offers::make(
                Path::new(old),
                Path::new(new),
                Path::new(patch),
                Path::new(out)
            )?
        ),
        ["plan", state, offer, sha] => {
            out!("{}", offers::plan(Path::new(state), Path::new(offer), sha)?)
        }
        ["unindex", state] => {
            let state = Path::new(state);
            let freed = search::remove(state)?;
            outln!(
                "search_index=missing\nsearch_index_bytes={}\nsearch_index_compacted={freed}",
                search::bytes(state)
            );
            if !freed {
                eprintln!("Индекс отключён. Закройте другие процессы чтения и повторите unindex, чтобы освободить место.");
            }
        }
        ["fetch", url, out, sha] => transfer::fetch(url, Path::new(out), sha)?,
        ["apply", state, patch, sha] => core::apply(Path::new(state), Path::new(patch), sha)?,
        ["list", state] => {
            let r = Reader::open(Path::new(state))?;
            let out = io::stdout();
            let mut out = io::BufWriter::new(out.lock());
            for e in r.entries()? {
                writeln!(out, "{}\t{}", clean(&e.path), clean(title(&e)))?;
            }
            out.flush()?;
        }
        ["read", state, path] => {
            let bytes = Reader::open(Path::new(state))?.read(path)?;
            io::stdout().lock().write_all(&bytes)?;
        }
        ["search", state, query] | ["search", state, query, "--titles"] => {
            let q = needle(query)?;
            let r = Reader::open(Path::new(state))?;
            let mut skipped = 0;
            let out = io::stdout();
            let mut out = io::BufWriter::new(out.lock());
            if a.len() == 4 {
                for e in r.entries()? {
                    if browsable(&e) && title_match(&e, &q) {
                        writeln!(out, "{}\t{}\t", clean(&e.path), clean(title(&e)))?;
                    }
                }
                out.flush()?;
                return Ok(());
            }
            if let Mode::Ready(idx) = Index::inspect(Path::new(state), r.edition()) {
                idx.visit(&q, 0, None, |h| {
                    writeln!(
                        out,
                        "{}\t{}\t{}",
                        clean(&h.path),
                        clean(&h.title),
                        clean(&h.snippet)
                    )?;
                    Ok(())
                })?;
                out.flush()?;
                if idx.meta.oversized > 0 {
                    eprintln!(
                        "Для {} крупных материалов проверены только заголовки.",
                        idx.meta.oversized
                    );
                }
                return Ok(());
            }
            for e in r.entries()? {
                match search_item(&r, &e, &q)? {
                    SearchHit::Yes(snippet) => writeln!(
                        out,
                        "{}\t{}\t{}",
                        clean(&e.path),
                        clean(title(&e)),
                        clean(&snippet)
                    )?,
                    SearchHit::TooLarge => skipped += 1,
                    SearchHit::No => {}
                }
            }
            out.flush()?;
            if skipped > 0 {
                eprintln!("Для {skipped} крупных материалов проверены только заголовки.");
            }
        }
        ["serve", state] => web::serve(Path::new(state), 8787, false)?,
        ["serve", state, "--open"] => web::serve(Path::new(state), 8787, true)?,
        ["serve", state, port, "--open"] => web::serve(
            Path::new(state),
            port.parse().context("Порт: 0–65535")?,
            true,
        )?,
        ["serve", state, port] => web::serve(
            Path::new(state),
            port.parse().context("Порт: 0–65535")?,
            false,
        )?,
        _ => bail!("Неизвестная команда или неверное число аргументов.\n\n{HELP}"),
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        if e.downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe)
        {
            return;
        }
        eprintln!("foliodelta: {e:#}");
        std::process::exit(1);
    }
}
