use std::io::Read;

use scraper::{ElementRef, Html, Node, Selector};

use crate::search::{collapse_ws, http_err, truncate_runes, SearchClient};

const MAX_READ_RUNES: usize = 16_000;
const CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

pub fn read_page(client: &SearchClient, raw_url: &str) -> Result<String, String> {
    let mut u = raw_url.trim().to_string();
    if u.is_empty() {
        return Err("网址为空".to_string());
    }
    if !u.starts_with("http://") && !u.starts_with("https://") {
        u = format!("https://{u}");
    }
    let req = client
        .agent()
        .get(&u)
        .set("User-Agent", CHROME_UA)
        .set("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8")
        .set("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
        .set("Sec-Fetch-Site", "none")
        .set("Sec-Fetch-Mode", "navigate")
        .set("Sec-Fetch-Dest", "document")
        .set("Sec-Fetch-User", "?1")
        .set("Upgrade-Insecure-Requests", "1");

    let (status, body) = match req.call() {
        Ok(resp) => {
            let st = resp.status();
            let mut buf = Vec::new();
            let _ = resp.into_reader().take(8 << 20).read_to_end(&mut buf);
            (st, buf)
        }
        Err(ureq::Error::Status(code, resp)) => {
            let mut buf = Vec::new();
            let _ = resp.into_reader().take(4096).read_to_end(&mut buf);
            (code, buf)
        }
        Err(e) => return Err(e.to_string()),
    };

    if !(200..300).contains(&status) {
        return Err(http_err("网页抓取", status, &body));
    }

    let html_str = String::from_utf8_lossy(&body);
    extract_markdown(&html_str)
}

pub fn extract_markdown(html_str: &str) -> Result<String, String> {
    let doc = Html::parse_document(html_str);
    let title_sel = Selector::parse("title").unwrap();
    let title = doc
        .select(&title_sel)
        .next()
        .map(|t| collapse_ws(&t.text().collect::<String>()))
        .unwrap_or_default();

    // Prefer <article>, then <main>, then <body>.
    let container = ["article", "main", "body"]
        .iter()
        .filter_map(|sel| Selector::parse(sel).ok())
        .filter_map(|s| doc.select(&s).next())
        .find(|el| {
            let text_len: usize = el.text().map(|t| t.trim().len()).sum();
            text_len >= 40
        })
        .or_else(|| Selector::parse("body").ok().and_then(|s| doc.select(&s).next()));

    let mut md = String::new();
    let demote_h1 = !title.is_empty();
    if let Some(root) = container {
        render_element(root, &mut md, demote_h1);
    }
    let mut out = normalize_blank_lines(md.trim());
    if out.is_empty() {
        return Err("未能从该网页抽取到正文".to_string());
    }
    if !title.is_empty() {
        let first_line = out.lines().next().unwrap_or("");
        if !first_line.contains(&title) {
            out = format!("# {title}\n\n{out}");
        }
    }
    Ok(truncate_runes(&out, MAX_READ_RUNES))
}

fn is_noise_tag(tag: &str) -> bool {
    matches!(
        tag,
        "script" | "style" | "noscript" | "iframe" | "svg" | "nav" | "footer" | "aside" | "form" | "button"
    )
}

fn render_element(el: ElementRef<'_>, out: &mut String, demote_h1: bool) {
    let tag = el.value().name();
    if is_noise_tag(tag) {
        return;
    }
    match tag {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let mut level = tag[1..].parse::<usize>().unwrap_or(2);
            if demote_h1 && level == 1 {
                level = 2;
            }
            let txt = collapse_ws(&el.text().collect::<String>());
            if !txt.is_empty() {
                out.push_str("\n\n");
                for _ in 0..level {
                    out.push('#');
                }
                out.push(' ');
                out.push_str(&txt);
                out.push_str("\n\n");
            }
        }
        "pre" => {
            let code: String = el.text().collect();
            let trimmed = code.trim_matches('\n');
            if !trimmed.is_empty() {
                out.push_str("\n\n```\n");
                out.push_str(trimmed);
                out.push_str("\n```\n\n");
            }
        }
        "code" => {
            let txt = el.text().collect::<String>();
            if !txt.trim().is_empty() {
                out.push('`');
                out.push_str(txt.trim());
                out.push('`');
            }
        }
        "p" => {
            let mut inner = String::new();
            render_children(el, &mut inner, demote_h1);
            let trimmed = inner.trim();
            if !trimmed.is_empty() {
                out.push_str("\n\n");
                out.push_str(trimmed);
                out.push_str("\n\n");
            }
        }
        "li" => {
            let mut inner = String::new();
            render_children(el, &mut inner, demote_h1);
            let trimmed = collapse_ws(inner.trim());
            if !trimmed.is_empty() {
                out.push_str("\n- ");
                out.push_str(&trimmed);
            }
        }
        "blockquote" => {
            let mut inner = String::new();
            render_children(el, &mut inner, demote_h1);
            let trimmed = inner.trim();
            if !trimmed.is_empty() {
                out.push_str("\n\n");
                for line in trimmed.lines() {
                    out.push_str("> ");
                    out.push_str(line);
                    out.push('\n');
                }
                out.push('\n');
            }
        }
        "a" => {
            let txt = collapse_ws(&el.text().collect::<String>());
            let href = el.value().attr("href").unwrap_or("").trim();
            if txt.is_empty() {
                return;
            }
            if href.starts_with("http://") || href.starts_with("https://") {
                out.push_str(&format!("[{txt}]({href})"));
            } else {
                out.push_str(&txt);
            }
        }
        "br" => out.push('\n'),
        "strong" | "b" => {
            let txt = collapse_ws(&el.text().collect::<String>());
            if !txt.is_empty() {
                out.push_str("**");
                out.push_str(&txt);
                out.push_str("**");
            }
        }
        "em" | "i" => {
            let txt = collapse_ws(&el.text().collect::<String>());
            if !txt.is_empty() {
                out.push('*');
                out.push_str(&txt);
                out.push('*');
            }
        }
        _ => render_children(el, out, demote_h1),
    }
}

fn render_children(el: ElementRef<'_>, out: &mut String, demote_h1: bool) {
    for child in el.children() {
        match child.value() {
            Node::Text(t) => {
                let raw = t.text.as_ref();
                let had_leading = raw.chars().next().is_some_and(|c| c.is_whitespace());
                let had_trailing = raw.chars().last().is_some_and(|c| c.is_whitespace());
                let s = collapse_ws(raw);
                if !s.is_empty() {
                    if had_leading && !out.is_empty() && !out.ends_with(|c: char| c.is_whitespace() || c == '(' || c == '[') {
                        out.push(' ');
                    }
                    out.push_str(&s);
                    if had_trailing {
                        out.push(' ');
                    }
                } else if had_leading && !out.is_empty() && !out.ends_with(|c: char| c.is_whitespace()) {
                    out.push(' ');
                }
            }
            Node::Element(_) => {
                if let Some(child_el) = ElementRef::wrap(child) {
                    render_element(child_el, out, demote_h1);
                }
            }
            _ => {}
        }
    }
}

fn normalize_blank_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blanks = 0usize;
    for line in s.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            blanks += 1;
            if blanks <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            blanks = 0;
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out.trim().to_string()
}
