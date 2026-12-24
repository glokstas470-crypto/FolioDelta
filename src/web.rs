use crate::{
    archive::{Entry, Kind},
    browsable,
    core::Reader,
    needle,
    reader_text::{decode, document_for, enc, escape, is_article, mime_base},
    search::{Index, Mode},
    search_item, title, title_match, SearchHit,
};
use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const PAGE: usize = 24;
const CSS: &str = include_str!("reader.css");
const TIMEOUT: Duration = Duration::from_secs(3);
const HEAD_LIMIT: usize = 16_384;
const CSP:&str="default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'; object-src 'none'; script-src 'none'; connect-src 'none'";
struct Response {
    status: u16,
    mime: &'static str,
    body: Vec<u8>,
}
impl Response {
    fn html(status: u16, title: &str, main: &str) -> Self {
        Self::edition_html(status, title, main, "")
    }
    fn edition_html(status: u16, title: &str, main: &str, edition: &str) -> Self {
        let label = if edition.is_empty() {
            String::new()
        } else {
            format!(
                " · Издание {}",
                escape(&edition.chars().take(12).collect::<String>())
            )
        };
        let html = format!(
            r##"<!doctype html><html lang="ru"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{} · FolioDelta</title><link rel="stylesheet" href="/style.css"><link rel="icon" href="/icon.png"></head><body><a class="skip" href="#content">К содержанию</a><header class="top"><div class="bar"><a class="brand" href="/"><span class="mark" aria-hidden="true">ƒ</span>FolioDelta<span class="version">0.2</span></a><span class="offline">Автономный режим</span></div></header><main class="shell" id="content">{}<footer class="foot"><span>FolioDelta · локальная библиотека{label}</span><a href="/">К каталогу ↑</a></footer></main></body></html>"##,
            escape(title),
            main
        );
        Self {
            status,
            mime: "text/html; charset=utf-8",
            body: html.into_bytes(),
        }
    }
    fn notice(status: u16, heading: &str, msg: &str) -> Self {
        Self::html(status,heading,&format!("<section class=\"pagehead\"><p class=\"kicker\">FolioDelta / библиотека</p><h1>{}</h1><p class=\"sub\">{}</p><a href=\"/\">Вернуться к каталогу</a></section>",escape(heading),escape(msg)))
    }
    fn send(&self, s: &mut TcpStream) -> io::Result<()> {
        let reason = match self.status {
            200 => "OK",
            204 => "No Content",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            413 => "Content Too Large",
            415 => "Unsupported Media Type",
            431 => "Request Header Fields Too Large",
            _ => "Internal Server Error",
        };
        write!(s,"HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nContent-Security-Policy: {}\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nCross-Origin-Resource-Policy: same-origin\r\nCross-Origin-Opener-Policy: same-origin\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",self.status,reason,self.mime,self.body.len(),CSP)?;
        s.write_all(&self.body)
    }
}
fn form(query: &str, titles: bool) -> String {
    let checked = if titles { " checked" } else { "" };
    format!(
        r#"<form action="/search" method="get" role="search"><div class="search"><label class="sr" for="query">Поиск по библиотеке</label><input id="query" name="q" type="search" placeholder="Слово или фраза" maxlength="256" value="{}" required><button type="submit">Найти</button></div><label class="title-scope"><input type="checkbox" name="scope" value="titles"{checked}> Только заголовки (без индекса)</label></form>"#,
        escape(query)
    )
}
fn row(out: &mut String, e: &Entry, snippet: &str) {
    row_fields(out, &e.path, title(e), snippet, None)
}
fn emphasis(s: &str, q: Option<&str>) -> String {
    let Some(q) = q.filter(|q| !q.is_empty()) else {
        return escape(s);
    };
    let lower = s.to_lowercase();
    let Some(start) = lower.find(q) else {
        return escape(s);
    };
    let end = start + q.len();
    let mut pos = 0;
    let mut from = None;
    let mut to = s.len();
    for (i, c) in s.char_indices() {
        let next = pos + c.to_lowercase().map(char::len_utf8).sum::<usize>();
        if from.is_none() && next > start {
            from = Some(i);
        }
        if next >= end {
            to = i + c.len_utf8();
            break;
        }
        pos = next;
    }
    let Some(from) = from else { return escape(s) };
    format!(
        "{}<mark>{}</mark>{}",
        escape(&s[..from]),
        escape(&s[from..to]),
        escape(&s[to..])
    )
}
fn row_fields(out: &mut String, path: &str, heading: &str, snippet: &str, q: Option<&str>) {
    write!(
        out,
        "<li><a class=\"row\" href=\"/article?p={}\"><span><b>{}</b><small>{}</small>",
        enc(path),
        emphasis(heading, q),
        escape(path)
    )
    .unwrap();
    if !snippet.is_empty() {
        write!(
            out,
            "<span class=\"excerpt\">{}</span>",
            emphasis(snippet, q)
        )
        .unwrap();
    }
    out.push_str("</span><span aria-hidden=\"true\" class=\"arrow\">↗</span></a></li>");
}
struct Catalog {
    state: PathBuf,
    edition: String,
    all: Vec<Entry>,
    articles: Vec<usize>,
}
impl Catalog {
    fn load(r: &Reader, state: &Path) -> Result<Self> {
        let mut all = r.entries()?;
        all.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        let articles = all
            .iter()
            .enumerate()
            .filter_map(|(i, e)| browsable(e).then_some(i))
            .collect();
        Ok(Self {
            state: state.to_path_buf(),
            all,
            articles,
            edition: r.edition().to_owned(),
        })
    }
    fn home(&self, index: usize) -> Response {
        let mi = mode_intro(&Index::inspect(&self.state, &self.edition));
        let count = self.articles.len();
        let start = index.saturating_mul(PAGE).min(count);
        let end = start.saturating_add(PAGE).min(count);
        let mut main = format!(
            r#"<section class="hero"><p class="kicker">Личная коллекция / ZIM</p><h1>Библиотека без сети</h1><p class="sub">Читайте сохранённые статьи и находите нужные фразы в их тексте. Всё остаётся на этом компьютере.</p>{}</section>{mi}<div class="sectionhead"><h2>Каталог материалов</h2><span class="pill">{} в каталоге</span></div>"#,
            form("", false),
            count
        );
        if count == 0 {
            main.push_str(
                "<p class=\"notice\">В этой версии нет текстовых статей или переходов.</p>",
            );
        } else if start >= count {
            main.push_str("<p class=\"notice\">Страница за пределами каталога.</p>");
        } else {
            main.push_str("<ol class=\"rows\">");
            for &i in &self.articles[start..end] {
                row(&mut main, &self.all[i], "");
            }
            main.push_str("</ol>");
        }
        main.push_str("<nav class=\"paging\" aria-label=\"Страницы каталога\">");
        if index > 0 {
            write!(main, "<a href=\"/?page={}\">← Назад</a>", index - 1).unwrap();
        }
        if end < count {
            write!(main, "<a href=\"/?page={}\">Дальше →</a>", index + 1).unwrap();
        }
        main.push_str("</nav>");
        Response::edition_html(200, "Каталог", &main, &self.edition)
    }
    fn search(&self, r: &Reader, query: &str, cursor: usize, titles: bool) -> Result<Response> {
        let q = match needle(query) {
            Ok(q) => q,
            Err(_) => {
                return Ok(Response::notice(
                    400,
                    "Нужен поисковый запрос",
                    "Введите слово или фразу длиной до 512 байт.",
                ))
            }
        };
        // Title-only search can serve an unindexed or freshly updated edition
        // from its pinned catalog; it never opens the index or reads a body.
        let mode = if titles {
            Mode::Missing
        } else {
            Index::inspect(&self.state, &self.edition)
        };
        let mut mi = if titles {
            String::from(
                r#"<div class="searchinfo" data-search-mode="titles"><div><strong>Только заголовки</strong><span>Проверяются названия статей и переходов, без чтения их текста.</span></div></div>"#,
            )
        } else {
            mode_intro(&mode)
        };
        if let Mode::Ready(idx) = &mode {
            if let Ok(response) = self.indexed(idx, query, &q, cursor) {
                return Ok(response);
            }
            mi = mode_intro(&Mode::Unavailable);
        }
        let n = self.articles.len();
        let start = cursor.min(n);
        let mut i = start;
        let mut hits = 0;
        let mut skipped = 0;
        let mut rows = String::new();
        let now = Instant::now();
        let budget = if titles { 4096 } else { 256 };
        while i < n && i - start < budget && hits < PAGE {
            let e = &self.all[self.articles[i]];
            i += 1;
            if titles {
                if title_match(e, &q) {
                    row_fields(&mut rows, &e.path, title(e), "", Some(&q));
                    hits += 1;
                }
            } else {
                match search_item(r, e, &q)? {
                    SearchHit::Yes(snippet) => {
                        row(&mut rows, e, &snippet);
                        hits += 1;
                    }
                    SearchHit::TooLarge => skipped += 1,
                    SearchHit::No => {}
                }
            }
            if now.elapsed() >= Duration::from_millis(1500) {
                break;
            }
        }
        let mut main = format!(
            r#"<div class="crumbs"><a href="/">Каталог</a> / Поиск</div><section class="pagehead"><p class="kicker">Поиск по библиотеке</p><h1>Результаты поиска</h1>{}</section>{mi}<div class="sectionhead"><h2>«{}»</h2><span class="pill">Найдено здесь: {hits}</span></div>"#,
            form(query, titles),
            escape(query)
        );
        if !rows.is_empty() {
            write!(main, "<ol class=\"rows\">{rows}</ol>").unwrap();
        } else {
            main.push_str(if i<n || start>0 {"<p class=\"notice\">В этой части каталога совпадений нет.</p>"} else {"<p class=\"notice\">Совпадений нет. Попробуйте более короткое слово или другую фразу.</p>"});
        }
        write!(
            main,
            "<p class=\"meta\">Проверено в этой части: {}. Позиция в каталоге: {i} из {n}.</p>",
            i - start
        )
        .unwrap();
        if skipped > 0 {
            write!(main,"<p class=\"notice\">Для {skipped} крупных материалов проверены только заголовки.</p>").unwrap();
        }
        if i < n {
            let scope = if titles { "&amp;scope=titles" } else { "" };
            write!(main,"<nav class=\"paging\"><a class=\"button\" href=\"/search?q={}&amp;cursor={i}{scope}\">Продолжить поиск →</a></nav>",enc(query)).unwrap();
        }
        Ok(Response::edition_html(200, "Поиск", &main, &self.edition))
    }
    fn indexed(&self, idx: &Index, query: &str, q: &str, offset: usize) -> Result<Response> {
        let total = idx.count(q)?;
        let start = offset.min(total);
        let mut rows = String::new();
        idx.visit(q, start, Some(PAGE), |h| {
            row_fields(&mut rows, &h.path, &h.title, &h.snippet, Some(q));
            Ok(())
        })?;
        let end = (start + PAGE).min(total);
        let short = q.chars().take(3).count() < 3;
        let kind = if short {
            "Короткий запрос: поиск подстроки в сохранённом тексте."
        } else {
            "Выше показаны наиболее релевантные совпадения; заголовки имеют больший вес."
        };
        let mut main = format!(
            r#"<div class="crumbs"><a href="/">Каталог</a> / Поиск</div><section class="pagehead"><p class="kicker">Индекс этого издания</p><h1>Результаты поиска</h1>{}</section><div class="searchinfo indexed" data-search-mode="indexed"><div><strong>Быстрый поиск</strong><span>{kind}</span></div><b>FTS5</b></div><div class="sectionhead"><h2>«{}»</h2><span class="pill" data-total="{total}">Найдено: {total}</span></div>"#,
            form(query, false),
            escape(query)
        );
        if rows.is_empty() {
            main.push_str(if total == 0 {
                "<p class=\"notice\">Совпадений нет. Попробуйте другую фразу.</p>"
            } else {
                "<p class=\"notice\">Эта страница за пределами результатов.</p>"
            });
        } else {
            write!(
                main,
                "<ol class=\"rows\">{rows}</ol><p class=\"meta\">Показано {}–{end} из {total}</p>",
                start + 1
            )
            .unwrap();
        }
        if idx.meta.oversized > 0 {
            write!(
                main,
                "<p class=\"notice\">Для {} крупных материалов проверены только заголовки.</p>",
                idx.meta.oversized
            )
            .unwrap();
        }
        main.push_str("<nav class=\"paging\" aria-label=\"Страницы результатов\">");
        if start > 0 {
            write!(
                main,
                "<a href=\"/search?q={}&amp;cursor={}\">← Назад</a>",
                enc(query),
                start.saturating_sub(PAGE)
            )
            .unwrap();
        }
        if end < total {
            write!(
                main,
                "<a class=\"button\" href=\"/search?q={}&amp;cursor={end}\">Дальше →</a>",
                enc(query)
            )
            .unwrap();
        }
        main.push_str("</nav>");
        Ok(Response::edition_html(200, "Поиск", &main, &self.edition))
    }
}
fn mode_intro(mode: &Mode) -> String {
    let (name, hint, tag, code) = match mode {
        Mode::Ready(i) => (
            "Быстрый поиск",
            format!("В индексе этого издания: {} материалов.", i.meta.docs),
            "FTS5",
            "indexed",
        ),
        Mode::Stale => (
            "Поиск без индекса",
            "Книга обновлена. Для нового издания запустите <code>foliodelta index STATE</code>."
                .to_string(),
            "По частям",
            "scan",
        ),
        Mode::Missing => (
            "Поиск без индекса",
            "Читайте сразу или ускорьте поиск командой <code>foliodelta index STATE</code>."
                .to_string(),
            "По частям",
            "scan",
        ),
        Mode::Unavailable => (
            "Поиск без индекса",
            "Индекс недоступен. Текст проверяется по частям.".to_string(),
            "По частям",
            "scan",
        ),
    };
    format!(
        r#"<div class="searchinfo {code}" data-search-mode="{code}"><div><strong>{name}</strong><span>{hint}</span></div><b>{tag}</b></div>"#
    )
}
fn resolve(r: &Reader, key: &str) -> Result<Option<Entry>> {
    let mut path = key.to_owned();
    let mut seen = HashSet::new();
    for _ in 0..64 {
        ensure!(seen.insert(path.clone()), "Redirect loop");
        let Some(e) = r.entry(&path)? else {
            return Ok(None);
        };
        match &e.kind {
            Kind::Item(_) => return Ok(Some(e)),
            Kind::Redirect(next) => path = next.clone(),
        }
    }
    bail!("Redirect chain too long")
}
fn raster_type(mime: &str, b: &[u8]) -> Option<&'static str> {
    match mime_base(mime).to_ascii_lowercase().as_str() {
        "image/png" if b.starts_with(b"\x89PNG\r\n\x1a\n") => Some("image/png"),
        "image/jpeg" if b.starts_with(b"\xff\xd8\xff") => Some("image/jpeg"),
        "image/gif" if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") => Some("image/gif"),
        "image/webp" if b.starts_with(b"RIFF") && b.get(8..12) == Some(&b"WEBP"[..]) => {
            Some("image/webp")
        }
        _ => None,
    }
}
fn asset_or_article(r: &Reader, path: &str, asset: bool) -> Result<Response> {
    let Some(e) = resolve(r, path)? else {
        return Ok(Response::notice(
            404,
            "Материал не найден",
            "Возможно, этот материал отсутствует в текущей версии библиотеки.",
        ));
    };
    let Kind::Item(mime) = &e.kind else {
        unreachable!()
    };
    if asset || !is_article(mime) {
        if !matches!(
            mime_base(mime).to_ascii_lowercase().as_str(),
            "image/png" | "image/jpeg" | "image/webp" | "image/gif"
        ) {
            return Ok(Response::notice(415,"Нет режима просмотра","Эта версия показывает текст и растровые изображения. Для исходных байтов используйте команду read."));
        }
        let b = r.read(&e.path)?;
        if b.len() > 16 * 1024 * 1024 {
            return Ok(Response::notice(
                413,
                "Изображение слишком большое",
                "Режим чтения поддерживает изображения размером до 16 МиБ.",
            ));
        }
        let Some(kind) = raster_type(mime, &b) else {
            return Ok(Response::notice(
                415,
                "Неподдерживаемое изображение",
                "Содержимое не соответствует заявленному формату.",
            ));
        };
        if asset {
            return Ok(Response {
                status: 200,
                mime: kind,
                body: b,
            });
        }
        let main=format!("<div class=\"crumbs\"><a href=\"/\">Каталог</a> / Изображение</div><section class=\"readerhead\"><h1>{}</h1></section><div class=\"sheet\"><img class=\"heroimg\" src=\"/asset?p={}\" alt=\"{}\"></div>",escape(title(&e)),enc(&e.path),escape(title(&e)));
        return Ok(Response::edition_html(200, title(&e), &main, r.edition()));
    }
    let bytes = r.read(&e.path)?;
    let Some(d) = document_for(&e.path, mime, &bytes, true, Some(title(&e))) else {
        return Ok(Response::notice(413,"Статья слишком большая","Откройте исходный материал командой read. Режим чтения ограничивает размер одной страницы."));
    };
    let alias = if path != e.path {
        format!("<p class=\"aliasnote\">Переход с <code>{}</code>. Источник указан для конечной статьи.</p>",escape(path))
    } else {
        String::new()
    };
    let provenance = match r.origin(&e.path)? {
        Some("base") => "Из основной книги",
        Some("base-delta") => "Из обновления · изменения к базовой статье",
        Some("overlay") => "Из обновления",
        _ => "Текущее издание",
    };
    let edition = escape(&r.edition().chars().take(12).collect::<String>());
    let main=format!("<div class=\"crumbs\"><a href=\"/\">Каталог</a> / Материал</div><header class=\"readerhead\"><p class=\"kicker\">Лист из коллекции</p><h1>{}</h1><p class=\"meta\">{} · <span class=\"sourcechip\">{provenance}</span> · Издание {edition}</p>{alias}</header><div class=\"sheet\"><article class=\"reader\">{}</article></div>",escape(title(&e)),escape(&e.path),d.html);
    Ok(Response::edition_html(200, title(&e), &main, r.edition()))
}
fn query(raw: &str) -> Option<HashMap<String, String>> {
    let mut out = HashMap::new();
    if raw.is_empty() {
        return Some(out);
    }
    for pair in raw.split('&') {
        let (k, v) = pair.split_once('=')?;
        if out.len() >= 8 {
            return None;
        }
        if out.insert(decode(k, true)?, decode(v, true)?).is_some() {
            return None;
        }
    }
    Some(out)
}
fn bad() -> Response {
    Response::notice(
        400,
        "Некорректный запрос",
        "Проверьте адрес или откройте каталог.",
    )
}
fn route(r: &Reader, cat: &Catalog, target: &str) -> Result<Response> {
    let (path, args) = target.split_once('?').unwrap_or((target, ""));
    let Some(params) = query(args) else {
        return Ok(bad());
    };
    let number = |k: &str| match params.get(k) {
        None => Some(0usize),
        Some(s) => s.parse::<usize>().ok(),
    };
    Ok(match path {
        "/" => {
            if let Some(page) = number("page") {
                cat.home(page)
            } else {
                bad()
            }
        }
        "/style.css" => Response {
            status: 200,
            mime: "text/css; charset=utf-8",
            body: CSS.as_bytes().to_vec(),
        },
        "/icon.png" | "/favicon.ico" => Response {
            status: 204,
            mime: "image/png",
            body: Vec::new(),
        },
        "/search" => match (
            params.get("q"),
            number("cursor"),
            params.get("scope").map(String::as_str),
        ) {
            (Some(q), Some(cursor), None) => cat.search(r, q, cursor, false)?,
            (Some(q), Some(cursor), Some("titles")) => cat.search(r, q, cursor, true)?,
            _ => bad(),
        },
        "/article" | "/asset" => match params.get("p") {
            Some(p) if !p.is_empty() => asset_or_article(r, p, path == "/asset")?,
            _ => bad(),
        },
        _ => Response::notice(
            404,
            "Страница не найдена",
            "Откройте локальный каталог, чтобы продолжить чтение.",
        ),
    })
}
fn request(head: &str, port: u16) -> std::result::Result<&str, u16> {
    let mut lines = head.split("\r\n");
    let mut words = lines.next().ok_or(400u16)?.split(' ');
    if words.next() != Some("GET") {
        return Err(405);
    }
    let target = words.next().ok_or(400u16)?;
    if !target.starts_with('/')
        || target.starts_with("//")
        || target.len() > 8192
        || !target.is_ascii()
        || target.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err(400);
    }
    if !matches!(words.next(), Some("HTTP/1.1" | "HTTP/1.0")) || words.next().is_some() {
        return Err(400);
    }
    let mut host = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let (key, value) = line.split_once(':').ok_or(400u16)?;
        let v = value.trim();
        if key.eq_ignore_ascii_case("host") && host.replace(v).is_some() {
            return Err(400);
        }
        if key.eq_ignore_ascii_case("sec-fetch-site") && v.eq_ignore_ascii_case("cross-site") {
            return Err(403);
        }
        if key.eq_ignore_ascii_case("transfer-encoding")
            || (key.eq_ignore_ascii_case("content-length") && v != "0")
        {
            return Err(400);
        }
    }
    let h = host.ok_or(403u16)?.to_ascii_lowercase();
    if !(h == format!("127.0.0.1:{port}")
        || h == format!("localhost:{port}")
        || (port == 80 && (h == "127.0.0.1" || h == "localhost")))
    {
        return Err(403);
    }
    Ok(target)
}
fn handle(s: &mut TcpStream, r: &Reader, cat: &Catalog, port: u16) -> Result<()> {
    let begin = Instant::now();
    let mut head = Vec::new();
    s.set_write_timeout(Some(Duration::from_secs(5)))?;
    loop {
        let left = TIMEOUT
            .checked_sub(begin.elapsed())
            .filter(|d| !d.is_zero())
            .context("Header timed out")?;
        s.set_read_timeout(Some(left))?;
        let mut buf = [0u8; 1024];
        let n = s.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        head.extend_from_slice(&buf[..n]);
        if head.len() > HEAD_LIMIT {
            Response::notice(431, "Слишком длинный запрос", "Откройте каталог.").send(s)?;
            return Ok(());
        }
        if let Some(i) = head.windows(4).position(|a| a == b"\r\n\r\n") {
            let resp = match std::str::from_utf8(&head[..i]) {
                Ok(h) => match request(h, port) {
                    Ok(target) => route(r, cat, target).unwrap_or_else(|e| {
                        eprintln!("FolioDelta: {e:#}");
                        Response::notice(
                            500,
                            "Не удалось прочитать материал",
                            "Проверьте доступность исходного архива и перезапустите приложение.",
                        )
                    }),
                    Err(status) => Response::notice(
                        status,
                        "Запрос отклонён",
                        "Используйте локальный адрес, показанный при запуске.",
                    ),
                },
                Err(_) => bad(),
            };
            resp.send(s)?;
            return Ok(());
        }
    }
}
fn open_url(url: &str) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut cmd = Command::new("rundll32");
        cmd.arg("url.dll,FileProtocolHandler");
        cmd
    };
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut cmd = Command::new("xdg-open");
    let mut child = cmd
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        if let Ok(status) = child.wait() {
            if !status.success() {
                eprintln!("Откройте напечатанный адрес в браузере.");
            }
        }
    });
    Ok(())
}
pub fn serve(state: &Path, port: u16, open: bool) -> Result<()> {
    serve_reader(state, port, open, Reader::open(state)?)
}
pub fn serve_reader(state: &Path, port: u16, open: bool, reader: Reader) -> Result<()> {
    let cat = Catalog::load(&reader, state)?;
    let listener = TcpListener::bind(("127.0.0.1", port))
        .context("Не удалось занять локальный порт. Попробуйте порт 0.")?;
    let actual = listener.local_addr()?.port();
    let url = format!("http://127.0.0.1:{actual}/");
    println!("{url}");
    io::stdout().flush()?;
    eprintln!("Библиотека открыта только на этом компьютере. Для остановки нажмите Ctrl+C.");
    if open && open_url(&url).is_err() {
        eprintln!("Не удалось запустить браузер автоматически. Откройте {url}");
    }
    for socket in listener.incoming() {
        match socket {
            Ok(mut s) => {
                let _ = handle(&mut s, &reader, &cat, actual);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_get() {
        assert_eq!(
            request("GET / HTTP/1.1\r\nHost: 127.0.0.1:1234", 1234),
            Ok("/")
        );
        assert_eq!(
            request("GET / HTTP/1.1\r\nHost: other.example:1234", 1234),
            Err(403)
        );
        assert_eq!(
            request(
                "GET / HTTP/1.1\r\nHost: localhost:1234\r\nSec-Fetch-Site: cross-site",
                1234
            ),
            Err(403)
        );
    }
    #[test]
    fn parse_query() {
        assert_eq!(query("q=a%2Bb+cc").unwrap()["q"], "a+b cc");
        assert!(query("q=a&q=b").is_none());
        assert!(query("q=%ff").is_none());
    }
    #[test]
    fn raster_types() {
        assert_eq!(
            raster_type("image/png", b"\x89PNG\r\n\x1a\n"),
            Some("image/png")
        );
        assert!(raster_type("image/svg+xml", b"<svg/>").is_none());
        assert!(raster_type("image/jpeg", b"plain text").is_none());
    }
}
