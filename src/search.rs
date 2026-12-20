use std::collections::HashSet;
use std::io::Read;
use std::time::Duration;

use scraper::{Html, Selector};
use serde_json::Value;
use url::Url;

use crate::proto::SearchResult;
use crate::settings::{ResolvedConfig, SearchError};

const CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

pub struct SearchClient {
    agent: ureq::Agent,
    cfg: ResolvedConfig,
}

impl SearchClient {
    pub fn new(cfg: ResolvedConfig, proxy_url: Option<String>) -> Result<Self, SearchError> {
        let mut builder = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(45));
        if let Some(p) = proxy_url {
            let proxy = ureq::Proxy::new(&p)
                .map_err(|e| SearchError::Setup(format!("解析网络代理地址失败：{e}")))?;
            builder = builder.proxy(proxy);
        }
        Ok(Self {
            agent: builder.build(),
            cfg,
        })
    }

    pub fn agent(&self) -> &ureq::Agent {
        &self.agent
    }

    fn effective_count(&self, requested: i32) -> usize {
        let mut n = requested;
        if n <= 0 {
            n = self.cfg.max_results;
        }
        if n <= 0 {
            n = 8;
        }
        if n > 20 {
            n = 20;
        }
        n as usize
    }

    fn endpoint_or<'a>(&'a self, def: &'a str) -> &'a str {
        let e = self.cfg.endpoint.trim();
        if e.is_empty() { def } else { e }
    }

    pub fn search(&self, query: &str, count: i32) -> Result<(Vec<SearchResult>, String), SearchError> {
        let q = query.trim();
        if q.is_empty() {
            return Err(SearchError::Other("搜索词为空".to_string()));
        }
        let n = self.effective_count(count);
        let channel = self.cfg.channel.trim().to_ascii_lowercase();
        if channel.is_empty() {
            return Err(SearchError::Setup(
                "还没选搜索渠道：在「定制与扩展 / 联网搜索」里选一个渠道（Tavily / 博查 / Brave / Serper，或搜索引擎）"
                    .to_string(),
            ));
        }
        if channel == "engine" {
            let label = engine_label(&self.cfg.engine).to_string();
            let res = self.engine_search(q, n).map_err(|e| SearchError::Other(format!("{label}：{e}")))?;
            if res.is_empty() {
                return Err(SearchError::NoResults(label));
            }
            return Ok((res.into_iter().take(n).collect(), label));
        }
        let label = provider_label(&channel).to_string();
        if self.cfg.api_key.trim().is_empty() {
            return Err(SearchError::Setup(format!(
                "搜索渠道 {label} 还没填 Key：在「定制与扩展 / 联网搜索」里填"
            )));
        }
        let res = self
            .provider_search(&channel, q, n)
            .map_err(|e| SearchError::Other(format!("{label}：{e}")))?;
        if res.is_empty() {
            return Err(SearchError::NoResults(label));
        }
        Ok((res.into_iter().take(n).collect(), label))
    }

    pub fn search_source(
        &self,
        source: &str,
        site: &str,
        query: &str,
        count: i32,
    ) -> Result<(Vec<SearchResult>, String), SearchError> {
        let src = source.trim().to_ascii_lowercase();
        let q = query.trim();
        if q.is_empty() {
            return Err(SearchError::Other("搜索词为空".to_string()));
        }
        let n = self.effective_count(count);
        match src.as_str() {
            "" | "web" => self.search(q, count),
            "github" => self
                .github_search(q, n)
                .map(|r| (r, "GitHub".to_string()))
                .map_err(SearchError::Other),
            "gitee" => self
                .gitee_search(q, n)
                .map(|r| (r, "Gitee".to_string()))
                .map_err(SearchError::Other),
            "wikipedia" | "wiki" => self.wikipedia_search(q, site, n).map_err(SearchError::Other),
            "fandom" => self.fandom_search(q, site, n).map_err(SearchError::Other),
            other => Err(SearchError::Other(format!(
                "未知来源 {other:?}（支持 web / github / gitee / wikipedia / fandom）"
            ))),
        }
    }

    fn apply_browser_headers(req: ureq::Request, html_accept: bool) -> ureq::Request {
        let mut r = req
            .set("User-Agent", CHROME_UA)
            .set("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
            .set("sec-ch-ua", "\"Not_A Brand\";v=\"8\", \"Chromium\";v=\"120\", \"Google Chrome\";v=\"120\"")
            .set("sec-ch-ua-mobile", "?0")
            .set("sec-ch-ua-platform", "\"Windows\"");
        if html_accept {
            r = r
                .set("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8")
                .set("Sec-Fetch-Site", "none")
                .set("Sec-Fetch-Mode", "navigate")
                .set("Sec-Fetch-Dest", "document")
                .set("Sec-Fetch-User", "?1")
                .set("Upgrade-Insecure-Requests", "1");
        } else {
            r = r.set("Accept", "application/json, text/plain, */*");
        }
        r
    }

    fn read_bounded(resp: ureq::Response, limit: usize) -> Vec<u8> {
        let mut buf = Vec::new();
        let _ = resp.into_reader().take(limit as u64).read_to_end(&mut buf);
        buf
    }

    fn post_json(&self, url: &str, payload: &Value, bearer: &str, extra: &[(&str, &str)]) -> Result<(u16, Vec<u8>), String> {
        let mut req = Self::apply_browser_headers(self.agent.post(url), false)
            .set("Content-Type", "application/json");
        if !bearer.is_empty() {
            req = req.set("Authorization", &format!("Bearer {bearer}"));
        }
        for &(k, v) in extra {
            req = req.set(k, v);
        }
        match req.send_json(payload.clone()) {
            Ok(resp) => {
                let status = resp.status();
                Ok((status, Self::read_bounded(resp, 4 << 20)))
            }
            Err(ureq::Error::Status(code, resp)) => Ok((code, Self::read_bounded(resp, 4 << 20))),
            Err(e) => Err(e.to_string()),
        }
    }

    fn get_bytes(&self, url: &str, html_accept: bool, extra: &[(&str, &str)], limit: usize) -> Result<(u16, Vec<u8>), String> {
        let mut req = Self::apply_browser_headers(self.agent.get(url), html_accept);
        for &(k, v) in extra {
            req = req.set(k, v);
        }
        match req.call() {
            Ok(resp) => {
                let status = resp.status();
                Ok((status, Self::read_bounded(resp, limit)))
            }
            Err(ureq::Error::Status(code, resp)) => Ok((code, Self::read_bounded(resp, limit))),
            Err(e) => Err(e.to_string()),
        }
    }

    fn provider_search(&self, provider: &str, query: &str, n: usize) -> Result<Vec<SearchResult>, String> {
        match provider {
            "tavily" => self.tavily_search(query, n),
            "bocha" => self.bocha_search(query, n),
            "brave" => self.brave_search(query, n),
            "serper" => self.serper_search(query, n),
            "vmh" => self.vmh_search(query, n),
            other => Err(format!("未知搜索渠道 {other:?}（支持 tavily / bocha / brave / serper / engine）")),
        }
    }

    fn vmh_search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, String> {
        let ep = self.endpoint_or("");
        if ep.is_empty() {
            return Err("VMH 搜索端点未就绪".to_string());
        }
        let (status, body) = self.post_json(
            ep,
            &serde_json::json!({ "query": query, "count": n }),
            self.cfg.api_key.trim(),
            &[],
        )?;
        if !(200..300).contains(&status) {
            return Err(http_err("VMH", status, &body));
        }
        let v: Value = serde_json::from_slice(&body).map_err(|e| format!("VMH 搜索响应解析失败：{e}"))?;
        let mut out = Vec::new();
        if let Some(arr) = v.get("results").and_then(|x| x.as_array()) {
            for r in arr {
                let u = r.get("url").and_then(|x| x.as_str()).unwrap_or("").trim();
                if u.is_empty() {
                    continue;
                }
                let title = r.get("title").and_then(|x| x.as_str()).unwrap_or("").trim();
                let mut snip = r.get("snippet").and_then(|x| x.as_str()).unwrap_or("").trim();
                if snip.is_empty() {
                    snip = r.get("content").and_then(|x| x.as_str()).unwrap_or("").trim();
                }
                out.push(SearchResult {
                    title: title.to_string(),
                    url: u.to_string(),
                    snippet: snip.to_string(),
                });
            }
        }
        Ok(out)
    }

    fn tavily_search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, String> {
        let ep = self.endpoint_or("https://api.tavily.com/search");
        let key = self.cfg.api_key.trim();
        let (status, body) = self.post_json(
            ep,
            &serde_json::json!({
                "api_key": key,
                "query": query,
                "max_results": n,
                "search_depth": "basic",
            }),
            key,
            &[],
        )?;
        if !(200..300).contains(&status) {
            return Err(http_err("Tavily", status, &body));
        }
        let v: Value = serde_json::from_slice(&body).map_err(|e| format!("Tavily 响应解析失败：{e}"))?;
        let mut out = Vec::new();
        if let Some(arr) = v.get("results").and_then(|x| x.as_array()) {
            for r in arr {
                out.push(SearchResult {
                    title: r.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    url: r.get("url").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    snippet: r.get("content").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                });
            }
        }
        Ok(out)
    }

    fn bocha_search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, String> {
        let ep = self.endpoint_or("https://api.bochaai.com/v1/web-search");
        let (status, body) = self.post_json(
            ep,
            &serde_json::json!({ "query": query, "count": n, "summary": true }),
            self.cfg.api_key.trim(),
            &[],
        )?;
        if !(200..300).contains(&status) {
            return Err(http_err("博查", status, &body));
        }
        let v: Value = serde_json::from_slice(&body).map_err(|e| format!("博查 响应解析失败：{e}"))?;
        let mut out = Vec::new();
        if let Some(arr) = v.pointer("/data/webPages/value").and_then(|x| x.as_array()) {
            for r in arr {
                let summary = r.get("summary").and_then(|x| x.as_str()).unwrap_or("").trim();
                let snippet = if summary.is_empty() {
                    r.get("snippet").and_then(|x| x.as_str()).unwrap_or("")
                } else {
                    summary
                };
                out.push(SearchResult {
                    title: r.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    url: r.get("url").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    snippet: snippet.to_string(),
                });
            }
        }
        Ok(out)
    }

    fn brave_search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, String> {
        let base = self.endpoint_or("https://api.search.brave.com/res/v1/web/search");
        let mut u = Url::parse(base).map_err(|e| e.to_string())?;
        u.query_pairs_mut()
            .append_pair("q", query)
            .append_pair("count", &n.to_string());
        let (status, body) = self.get_bytes(
            u.as_str(),
            false,
            &[("X-Subscription-Token", self.cfg.api_key.trim()), ("Accept", "application/json")],
            4 << 20,
        )?;
        if !(200..300).contains(&status) {
            return Err(http_err("Brave", status, &body));
        }
        let v: Value = serde_json::from_slice(&body).map_err(|e| format!("Brave 响应解析失败：{e}"))?;
        let mut out = Vec::new();
        if let Some(arr) = v.pointer("/web/results").and_then(|x| x.as_array()) {
            for r in arr {
                out.push(SearchResult {
                    title: r.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    url: r.get("url").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    snippet: r.get("description").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                });
            }
        }
        Ok(out)
    }

    fn serper_search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, String> {
        let ep = self.endpoint_or("https://google.serper.dev/search");
        let (status, body) = self.post_json(
            ep,
            &serde_json::json!({ "q": query, "num": n }),
            "",
            &[("X-API-KEY", self.cfg.api_key.trim())],
        )?;
        if !(200..300).contains(&status) {
            return Err(http_err("Serper", status, &body));
        }
        let v: Value = serde_json::from_slice(&body).map_err(|e| format!("Serper 响应解析失败：{e}"))?;
        let mut out = Vec::new();
        if let Some(arr) = v.get("organic").and_then(|x| x.as_array()) {
            for r in arr {
                out.push(SearchResult {
                    title: r.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    url: r.get("link").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    snippet: r.get("snippet").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                });
            }
        }
        Ok(out)
    }

    fn engine_search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, String> {
        let eng = self.cfg.engine.trim().to_ascii_lowercase();
        let raw = match eng.as_str() {
            "duckduckgo" | "ddg" => {
                let base = std::env::var("VTL_WEB_SEARCH_DDG_URL")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "https://html.duckduckgo.com/html/".to_string());
                let mut u = Url::parse(&base).map_err(|e| e.to_string())?;
                u.query_pairs_mut().append_pair("q", query).append_pair("kl", "wt-wt");
                let (status, body) = self.get_bytes(u.as_str(), true, &[], 8 << 20)?;
                if !(200..300).contains(&status) {
                    return Err(format!("搜索引擎返回 HTTP {status}"));
                }
                let html = String::from_utf8_lossy(&body);
                let parsed = parse_ddg_results(&html, 30);
                if parsed.is_empty() {
                    return Err("DuckDuckGo 未解析到结果（页面结构可能已变化或被拦截）".to_string());
                }
                parsed
            }
            _ => {
                let base = std::env::var("VTL_WEB_SEARCH_BING_URL")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "https://cn.bing.com/search".to_string());
                let mut u = Url::parse(&base).map_err(|e| e.to_string())?;
                u.query_pairs_mut().append_pair("q", query).append_pair("count", "20");
                let (status, body) = self.get_bytes(u.as_str(), true, &[], 8 << 20)?;
                if !(200..300).contains(&status) {
                    return Err(format!("搜索引擎返回 HTTP {status}"));
                }
                let html = String::from_utf8_lossy(&body);
                let parsed = parse_bing_results(&html, 30);
                if parsed.is_empty() {
                    return Err("Bing 未解析到结果（页面结构可能已变化或被拦截）".to_string());
                }
                parsed
            }
        };
        Ok(clean_engine_results(raw, n))
    }

    fn github_search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, String> {
        let mut u = Url::parse("https://api.github.com/search/repositories").unwrap();
        u.query_pairs_mut()
            .append_pair("q", query)
            .append_pair("per_page", &n.to_string())
            .append_pair("sort", "stars")
            .append_pair("order", "desc");
        let auth = if self.cfg.github_token.trim().is_empty() {
            String::new()
        } else {
            format!("Bearer {}", self.cfg.github_token.trim())
        };
        let mut extra = vec![
            ("Accept", "application/vnd.github+json"),
            ("X-GitHub-Api-Version", "2022-11-28"),
        ];
        if !auth.is_empty() {
            extra.push(("Authorization", &auth));
        }
        let (status, body) = self.get_bytes(u.as_str(), false, &extra, 4 << 20)?;
        if !(200..300).contains(&status) {
            return Err(http_err("GitHub", status, &body));
        }
        let v: Value = serde_json::from_slice(&body).map_err(|e| format!("GitHub 响应解析失败：{e}"))?;
        let mut out = Vec::new();
        if let Some(arr) = v.get("items").and_then(|x| x.as_array()) {
            for r in arr {
                let stars = r.get("stargazers_count").and_then(|x| x.as_i64()).unwrap_or(0);
                let lang = r.get("language").and_then(|x| x.as_str()).unwrap_or("").trim();
                let mut meta = format!("★{stars}");
                if !lang.is_empty() {
                    meta.push_str(" · ");
                    meta.push_str(lang);
                }
                let desc = r.get("description").and_then(|x| x.as_str()).unwrap_or("").trim();
                let snip = if desc.is_empty() {
                    meta
                } else {
                    format!("{meta} — {desc}")
                };
                out.push(SearchResult {
                    title: r.get("full_name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    url: r.get("html_url").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    snippet: snip,
                });
            }
        }
        Ok(out)
    }

    fn gitee_search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, String> {
        let mut u = Url::parse("https://gitee.com/api/v5/search/repositories").unwrap();
        u.query_pairs_mut()
            .append_pair("q", query)
            .append_pair("per_page", &n.to_string())
            .append_pair("order", "desc");
        let (status, body) = self.get_bytes(u.as_str(), false, &[], 4 << 20)?;
        if !(200..300).contains(&status) {
            return Err(http_err("Gitee", status, &body));
        }
        let items: Vec<Value> = serde_json::from_slice(&body).map_err(|e| format!("Gitee 响应解析失败：{e}"))?;
        let mut out = Vec::new();
        for r in items {
            let stars = r.get("stargazers_count").and_then(|x| x.as_i64()).unwrap_or(0);
            let desc = r.get("description").and_then(|x| x.as_str()).unwrap_or("").trim();
            let snip = if desc.is_empty() {
                format!("★{stars}")
            } else {
                format!("★{stars} — {desc}")
            };
            out.push(SearchResult {
                title: r.get("full_name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                url: r.get("html_url").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                snippet: snip,
            });
        }
        Ok(out)
    }

    fn wikipedia_search(&self, query: &str, site: &str, n: usize) -> Result<(Vec<SearchResult>, String), String> {
        let s = site.trim();
        let host = if s.is_empty() {
            "zh.wikipedia.org".to_string()
        } else if s.contains('.') {
            s.to_string()
        } else {
            format!("{s}.wikipedia.org")
        };
        let res = self.mediawiki_search(
            &format!("https://{host}/w/api.php"),
            &format!("https://{host}/wiki/"),
            query,
            n,
        )?;
        Ok((res, format!("维基百科({host})")))
    }

    fn fandom_search(&self, query: &str, site: &str, n: usize) -> Result<(Vec<SearchResult>, String), String> {
        let s = site.trim();
        if s.is_empty() {
            return Err("fandom 需要 site（粉丝维基名，如 minecraft、starwars）".to_string());
        }
        let host = if s.contains('.') {
            s.to_string()
        } else {
            format!("{s}.fandom.com")
        };
        let res = self.mediawiki_search(
            &format!("https://{host}/api.php"),
            &format!("https://{host}/wiki/"),
            query,
            n,
        )?;
        Ok((res, format!("Fandom({host})")))
    }

    fn mediawiki_search(&self, api_url: &str, article_base: &str, query: &str, n: usize) -> Result<Vec<SearchResult>, String> {
        let mut u = Url::parse(api_url).map_err(|e| e.to_string())?;
        u.query_pairs_mut()
            .append_pair("action", "query")
            .append_pair("list", "search")
            .append_pair("srsearch", query)
            .append_pair("srlimit", &n.to_string())
            .append_pair("srprop", "snippet")
            .append_pair("format", "json");
        let (status, body) = self.get_bytes(u.as_str(), false, &[], 4 << 20)?;
        if !(200..300).contains(&status) {
            return Err(http_err("MediaWiki", status, &body));
        }
        let v: Value = serde_json::from_slice(&body).map_err(|e| format!("MediaWiki 响应解析失败：{e}"))?;
        let mut out = Vec::new();
        if let Some(arr) = v.pointer("/query/search").and_then(|x| x.as_array()) {
            for r in arr {
                let title = r.get("title").and_then(|x| x.as_str()).unwrap_or("").trim();
                if title.is_empty() {
                    continue;
                }
                let article = format!("{article_base}{}", title.replace(' ', "_"));
                let snippet = strip_html_tags(r.get("snippet").and_then(|x| x.as_str()).unwrap_or(""));
                out.push(SearchResult {
                    title: title.to_string(),
                    url: article,
                    snippet,
                });
            }
        }
        if out.is_empty() {
            return Err("未找到结果".to_string());
        }
        Ok(out)
    }
}

pub fn http_err(provider: &str, status: u16, body: &[u8]) -> String {
    let s = String::from_utf8_lossy(body);
    let trimmed = s.trim();
    let msg: String = trimmed.chars().take(300).collect();
    format!("{provider} 返回 HTTP {status}：{msg}")
}

pub fn provider_label(provider: &str) -> &str {
    match provider {
        "tavily" => "Tavily",
        "bocha" => "博查 Bocha",
        "brave" => "Brave Search",
        "serper" => "Serper",
        "vmh" => "VMH Cloud Search",
        other => other,
    }
}

pub fn engine_label(engine: &str) -> &str {
    if engine.trim().eq_ignore_ascii_case("duckduckgo") {
        "DuckDuckGo"
    } else {
        "Bing"
    }
}

pub fn format_results(query: &str, label: &str, results: &[SearchResult]) -> String {
    if results.is_empty() {
        return "No results.".to_string();
    }
    let mut out = format!("Search results for {query:?} (via {label}):\n");
    for (i, r) in results.iter().enumerate() {
        out.push_str(&format!("\n{}. {}\n   {}\n", i + 1, r.title.trim(), r.url.trim()));
        let snip = r.snippet.trim();
        if !snip.is_empty() {
            out.push_str("   ");
            out.push_str(&snip.replace('\n', " "));
            out.push('\n');
        }
    }
    out
}

pub fn is_http_url(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

pub fn parse_bing_results(html_str: &str, n: usize) -> Vec<SearchResult> {
    let doc = Html::parse_document(html_str);
    let li_sel = Selector::parse("li.b_algo").unwrap();
    let h2_a_sel = Selector::parse("h2 a").unwrap();
    let h2_sel = Selector::parse("h2").unwrap();
    let p_sel = Selector::parse("p").unwrap();
    let mut out = Vec::new();
    for li in doc.select(&li_sel) {
        let Some(a) = li.select(&h2_a_sel).next() else {
            continue;
        };
        let href = a.value().attr("href").unwrap_or("").trim();
        let title = li
            .select(&h2_sel)
            .next()
            .map(|h| collapse_ws(&h.text().collect::<String>()))
            .unwrap_or_default();
        if !is_http_url(href) || title.is_empty() {
            continue;
        }
        let snippet = li
            .select(&p_sel)
            .map(|p| collapse_ws(&p.text().collect::<String>()))
            .find(|t| !t.is_empty())
            .unwrap_or_default();
        out.push(SearchResult {
            title,
            url: href.to_string(),
            snippet,
        });
        if out.len() >= n {
            break;
        }
    }
    out
}

pub fn parse_ddg_results(html_str: &str, n: usize) -> Vec<SearchResult> {
    let doc = Html::parse_document(html_str);
    let body_sel = Selector::parse("div.result__body").unwrap();
    let fallback_sel = Selector::parse("div.result").unwrap();
    let a_sel = Selector::parse("a.result__a").unwrap();
    let sn_sel = Selector::parse("a.result__snippet").unwrap();

    let mut bodies: Vec<_> = doc.select(&body_sel).collect();
    if bodies.is_empty() {
        bodies = doc.select(&fallback_sel).collect();
    }
    let mut out = Vec::new();
    for body in bodies {
        let Some(a) = body.select(&a_sel).next() else {
            continue;
        };
        let href = decode_ddg_href(a.value().attr("href").unwrap_or(""));
        let title = collapse_ws(&a.text().collect::<String>());
        if !is_http_url(&href) || title.is_empty() {
            continue;
        }
        let snippet = body
            .select(&sn_sel)
            .next()
            .map(|sn| collapse_ws(&sn.text().collect::<String>()))
            .unwrap_or_default();
        out.push(SearchResult {
            title,
            url: href,
            snippet,
        });
        if out.len() >= n {
            break;
        }
    }
    out
}

pub fn decode_ddg_href(href: &str) -> String {
    let h = href.trim();
    if h.is_empty() {
        return String::new();
    }
    if is_http_url(h) {
        return h.to_string();
    }
    let probe = if h.starts_with("//") {
        format!("https:{h}")
    } else if h.starts_with('/') {
        format!("https://duckduckgo.com{h}")
    } else {
        h.to_string()
    };
    if let Ok(u) = Url::parse(&probe) {
        for (k, v) in u.query_pairs() {
            if k == "uddg" && !v.is_empty() {
                return v.into_owned();
            }
        }
    }
    h.to_string()
}

pub fn clean_engine_results(input: Vec<SearchResult>, n: usize) -> Vec<SearchResult> {
    let cap = if n == 0 { 8 } else { n };
    let mut seen = HashSet::new();
    let mut real = Vec::new();
    let mut homes = Vec::new();
    for r in input {
        let u = r.url.trim().to_string();
        if u.is_empty() || !seen.insert(u.clone()) {
            continue;
        }
        if is_bare_homepage(&u) {
            homes.push(r);
        } else {
            real.push(r);
        }
    }
    let mut out = real;
    for h in homes.into_iter().take(3) {
        if out.len() >= cap {
            break;
        }
        out.push(h);
    }
    out.truncate(cap);
    out
}

pub fn is_bare_homepage(raw: &str) -> bool {
    let Ok(u) = Url::parse(raw) else {
        return false;
    };
    let p = u.path().trim_matches('/').to_ascii_lowercase();
    matches!(p.as_str(), "" | "index.html" | "index.htm" | "index.php" | "home")
}

pub fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for ch in s.chars() {
        match ch {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let replaced = out
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");
    collapse_ws(&replaced)
}

pub fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn truncate_runes(s: &str, max_runes: usize) -> String {
    let mut chars = s.chars();
    let prefix: String = chars.by_ref().take(max_runes).collect();
    if chars.next().is_none() {
        return s.to_string();
    }
    format!("{prefix}\n…（内容过长已截断）")
}
