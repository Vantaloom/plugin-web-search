#[path = "../../../Vantaloom-ui/sdk/rust/diagnostics.rs"]
mod diagnostics;
mod http_server;
mod kernel_client;
mod proto;
mod reader;
mod search;
mod settings;

use std::sync::Arc;

use serde::Deserialize;

use crate::http_server::{decode_req, encode_resp, serve_loopback, ConnectError, PluginEnv, RawRequest, RawResponse};
use crate::kernel_client::HttpKernelClient;
use crate::proto::{
    CapabilityToolDescriptor, DescribeCapabilitiesResponse, InvokeCapabilityToolRequest,
    InvokeCapabilityToolResponse, SaveWebSearchSettingsRequest, SearchRequest, SearchResponse,
};
use crate::search::{format_results, SearchClient};
use crate::settings::{SearchError, SettingsStore};

const PLUGIN_ID: &str = "builtin.web-search";
const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");
const SEARCH_TOOL: &str = "vantaloom_web_search";
const READ_TOOL: &str = "vantaloom_web_read";

const SEARCH_SCHEMA: &str = r#"{"type":"object","properties":{"query":{"type":"string","description":"what to search for"},"count":{"type":"integer","description":"how many results (default from settings, at most 20)"},"source":{"type":"string","enum":["web","github","gitee","wikipedia","fandom"],"description":"web (default) uses the search channel the user chose; github / gitee search repositories; wikipedia / fandom search that wiki"},"site":{"type":"string","description":"wikipedia: language code (en, zh…) or host; fandom: the wiki's name (<site>.fandom.com, required)"}},"required":["query"]}"#;
const READ_SCHEMA: &str = r#"{"type":"object","properties":{"url":{"type":"string","description":"the web page to read (http or https)"}},"required":["url"]}"#;

pub struct WebSearchApp {
    pub settings: SettingsStore,
}

impl WebSearchApp {
    pub fn handle(&self, req: &RawRequest) -> RawResponse {
        match req.path.as_str() {
            "/vantaloom.plugins.web_search.v1.WebSearchService/GetWebSearchSettings" => {
                match self.settings.get_settings() {
                    Ok(resp) => encode_resp(req.codec, &resp),
                    Err(e) => e.into_response(),
                }
            }
            "/vantaloom.plugins.web_search.v1.WebSearchService/SaveWebSearchSettings" => {
                let parsed: SaveWebSearchSettingsRequest = match decode_req(req) {
                    Ok(r) => r,
                    Err(e) => return e.into_response(),
                };
                match self.settings.save_settings(parsed) {
                    Ok(resp) => encode_resp(req.codec, &resp),
                    Err(e) => e.into_response(),
                }
            }
            "/vantaloom.plugins.web_search.v1.WebSearchService/Search" => {
                let parsed: SearchRequest = match decode_req(req) {
                    Ok(r) => r,
                    Err(e) => return e.into_response(),
                };
                match self.rpc_search(parsed) {
                    Ok(resp) => encode_resp(req.codec, &resp),
                    Err(e) => e.into_response(),
                }
            }
            "/vantaloom.harness.v1.HarnessCapabilityService/DescribeCapabilities" => {
                let resp = DescribeCapabilitiesResponse {
                    plugin_id: PLUGIN_ID.to_string(),
                    plugin_version: PLUGIN_VERSION.to_string(),
                    tools: vec![
                        CapabilityToolDescriptor {
                            name: SEARCH_TOOL.to_string(),
                            title: "Web Search".to_string(),
                            description: "Search the web and get results (title, address, snippet). Use it for current information, documentation, news, or anything beyond your knowledge; then read the pages you need with vantaloom_web_read. source \"github\" / \"gitee\" searches repositories, \"wikipedia\" / \"fandom\" searches that wiki directly.".to_string(),
                            input_schema_json: SEARCH_SCHEMA.to_string(),
                            risk_level: 1, // CAPABILITY_RISK_LEVEL_READ_ONLY
                            read_only: true,
                            parallel_safe: true,
                            supersede_order: 0,
                            owner_plugin_id: PLUGIN_ID.to_string(),
                        },
                        CapabilityToolDescriptor {
                            name: READ_TOOL.to_string(),
                            title: "Read Web Page".to_string(),
                            description: "Read a web page as clean Markdown (its main content, title first; long pages are cut). Use it on addresses from vantaloom_web_search or ones the user gives.".to_string(),
                            input_schema_json: READ_SCHEMA.to_string(),
                            risk_level: 1,
                            read_only: true,
                            parallel_safe: true,
                            supersede_order: 0,
                            owner_plugin_id: PLUGIN_ID.to_string(),
                        },
                    ],
                };
                encode_resp(req.codec, &resp)
            }
            "/vantaloom.harness.v1.HarnessCapabilityService/InvokeCapabilityTool" => {
                let parsed: InvokeCapabilityToolRequest = match decode_req(req) {
                    Ok(r) => r,
                    Err(e) => return e.into_response(),
                };
                match self.rpc_invoke_tool(parsed) {
                    Ok(resp) => encode_resp(req.codec, &resp),
                    Err(e) => e.into_response(),
                }
            }
            _ => ConnectError::not_found(format!("unknown procedure {}", req.path)).into_response(),
        }
    }

    fn build_client(&self) -> Result<SearchClient, SearchError> {
        let cfg = self.settings.resolve()?;
        let proxy = self.settings.resolve_proxy(&cfg.proxy_id)?;
        SearchClient::new(cfg, proxy)
    }

    fn rpc_search(&self, req: SearchRequest) -> Result<SearchResponse, ConnectError> {
        let query = req.query.trim().to_string();
        if query.is_empty() {
            return Err(ConnectError::invalid_argument("搜索词为空"));
        }
        let client = self
            .build_client()
            .map_err(|e| ConnectError::failed_precondition(e.message()))?;
        let (results, label) = match client.search(&query, req.count) {
            Ok((r, l)) => (r, l),
            Err(SearchError::Setup(msg)) => return Err(ConnectError::failed_precondition(msg)),
            Err(SearchError::NoResults(label)) => (Vec::new(), label),
            Err(SearchError::Other(msg)) => return Err(ConnectError::unavailable(msg)),
        };
        let text = format_results(&query, &label, &results);
        Ok(SearchResponse { results, label, text })
    }

    fn rpc_invoke_tool(
        &self,
        req: InvokeCapabilityToolRequest,
    ) -> Result<InvokeCapabilityToolResponse, ConnectError> {
        let name = req.tool_name.as_str();
        if name != SEARCH_TOOL && name != READ_TOOL {
            return Err(ConnectError::not_found(format!("unknown tool {name:?}")));
        }
        let client = match self.build_client() {
            Ok(c) => c,
            Err(e) => {
                diagnostics::report("web.client", "failed_precondition", "dependency");
                return Ok(InvokeCapabilityToolResponse {
                    content_text: e.message().to_string(),
                    is_error: true,
                });
            }
        };
        if name == SEARCH_TOOL {
            #[derive(Deserialize, Default)]
            struct SearchArgs {
                #[serde(default)]
                query: String,
                #[serde(default)]
                count: i32,
                #[serde(default)]
                source: String,
                #[serde(default)]
                site: String,
            }
            let args: SearchArgs = match serde_json::from_str(&req.arguments_json) {
                Ok(a) => a,
                Err(e) => {
                    diagnostics::report("web.search", "invalid_argument", "syntax_error");
                    return Ok(InvokeCapabilityToolResponse {
                        content_text: format!("invalid arguments: {e}"),
                        is_error: true,
                    });
                }
            };
            match client.search_source(&args.source, &args.site, &args.query, args.count) {
                Ok((results, label)) => Ok(InvokeCapabilityToolResponse {
                    content_text: format_results(&args.query, &label, &results),
                    is_error: false,
                }),
                Err(e) => {
                    diagnostics::report("web.search", "unavailable", "unknown");
                    Ok(InvokeCapabilityToolResponse {
                        content_text: format!("搜索失败：{}", e.message()),
                        is_error: true,
                    })
                }
            }
        } else {
            #[derive(Deserialize, Default)]
            struct ReadArgs {
                #[serde(default)]
                url: String,
            }
            let args: ReadArgs = match serde_json::from_str(&req.arguments_json) {
                Ok(a) => a,
                Err(e) => {
                    diagnostics::report("web.read", "invalid_argument", "syntax_error");
                    return Ok(InvokeCapabilityToolResponse {
                        content_text: format!("invalid arguments: {e}"),
                        is_error: true,
                    });
                }
            };
            match reader::read_page(&client, &args.url) {
                Ok(md) => Ok(InvokeCapabilityToolResponse {
                    content_text: md,
                    is_error: false,
                }),
                Err(e) => {
                    diagnostics::report("web.read", "unavailable", "unknown");
                    Ok(InvokeCapabilityToolResponse {
                        content_text: format!("读网页失败：{e}"),
                        is_error: true,
                    })
                }
            }
        }
    }
}

fn main() {
    let env = Arc::new(PluginEnv::from_process(PLUGIN_ID));
    diagnostics::start(&env.kernel_url, &env.plugin_id, &env.internal_token);
    let kernel = Arc::new(HttpKernelClient::new((*env).clone()));
    let store = SettingsStore::new(&env.data_dir, env.node_id.clone(), kernel.clone(), kernel)
        .unwrap_or_else(|e| {
            eprintln!("web-search-rs init failed: {e}");
            std::process::exit(1);
        });
    let app = Arc::new(WebSearchApp { settings: store });
    if let Err(e) = serve_loopback(env, move |req| app.handle(req)) {
        eprintln!("web-search-rs serve failed: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use prost::Message;
    use crate::http_server::WireCodec;
    use crate::kernel_client::{KernelCapabilities, VaultClient, VmhStatus};
    use crate::proto::{DescribeCapabilitiesResponse, GetWebSearchSettingsResponse, WebSearchSettings};
    use crate::search::{clean_engine_results, decode_ddg_href, is_bare_homepage, parse_bing_results, strip_html_tags};

    struct FakeVault(Mutex<HashMap<String, String>>);
    impl VaultClient for FakeVault {
        fn list_keys(&self, ns: &str) -> Result<Vec<String>, String> {
            let g = self.0.lock().unwrap();
            let prefix = format!("{ns}/");
            Ok(g.keys().filter_map(|k| k.strip_prefix(&prefix).map(|s| s.to_string())).collect())
        }
        fn get_secret(&self, ns: &str, key: &str) -> Result<Option<String>, String> {
            Ok(self.0.lock().unwrap().get(&format!("{ns}/{key}")).cloned())
        }
        fn put_secret(&self, ns: &str, key: &str, val: &str) -> Result<(), String> {
            self.0.lock().unwrap().insert(format!("{ns}/{key}"), val.to_string());
            Ok(())
        }
        fn delete_secret(&self, ns: &str, key: &str) -> Result<(), String> {
            self.0.lock().unwrap().remove(&format!("{ns}/{key}"));
            Ok(())
        }
    }

    struct FakeCaps;
    impl KernelCapabilities for FakeCaps {
        fn fetch_vmh_status(&self) -> Option<VmhStatus> { None }
        fn resolve_proxy(&self, proxy_id: &str) -> Result<Option<String>, String> {
            if proxy_id.is_empty() || proxy_id.eq_ignore_ascii_case("direct") {
                Ok(None)
            } else {
                Err("proxy unavailable".to_string())
            }
        }
    }

    #[test]
    fn test_bing_parse_and_clean_engine() {
        let doc = r#"<ol id="b_results">
            <li class="b_algo">
                <h2><a href="https://example.com/page">Example Title</a></h2>
                <div class="b_caption"><p>This is the snippet text.</p></div>
            </li>
            <li class="b_algo b_algoBigWiki">
                <h2><a href="https://golang.org">Go</a></h2>
                <p class="b_lineclamp2">Build simple, secure software.</p>
            </li>
            <li class="b_ad">ignored</li>
        </ol>"#;
        let out = parse_bing_results(doc, 10);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].title, "Example Title");
        assert_eq!(out[0].url, "https://example.com/page");
        assert_eq!(out[0].snippet, "This is the snippet text.");
        assert_eq!(out[1].url, "https://golang.org");

        let cleaned = clean_engine_results(out, 8);
        assert_eq!(cleaned[0].url, "https://example.com/page");
        assert!(is_bare_homepage("https://golang.org"));
    }

    #[test]
    fn test_ddg_decode_and_strip_html() {
        assert_eq!(
            decode_ddg_href("//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa%3Fx%3D1&rut=abc"),
            "https://example.com/a?x=1"
        );
        assert_eq!(
            strip_html_tags(r#"The <span class="searchmatch">Transformer</span> is a deep learning &amp; &quot;model&quot;"#),
            r#"The Transformer is a deep learning & "model""#
        );
    }

    #[test]
    fn test_extract_markdown() {
        let html = r#"<html><head><title>Rust Plugin</title></head>
            <body><nav>menu</nav><article><h2>Intro</h2><p>Hello <strong>Rust</strong> world with enough content to pass length check.</p></article></body></html>"#;
        let md = reader::extract_markdown(html).unwrap();
        assert!(md.starts_with("# Rust Plugin"));
        assert!(md.contains("## Intro"));
        assert!(md.contains("**Rust**"));
        assert!(!md.contains("menu"));
    }

    #[test]
    fn test_json_and_proto_wire_parity() {
        let tmp = std::env::temp_dir().join(format!("ws-rs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let vault = Arc::new(FakeVault(Mutex::new(HashMap::new())));
        let store = SettingsStore::new(tmp.to_str().unwrap(), "local".to_string(), vault, Arc::new(FakeCaps)).unwrap();
        let app = WebSearchApp { settings: store };

        // 1. DescribeCapabilities via Protobuf binary wire
        let desc_resp = app.handle(&RawRequest {
            path: "/vantaloom.harness.v1.HarnessCapabilityService/DescribeCapabilities".to_string(),
            codec: WireCodec::Proto,
            body: Vec::new(),
        });
        assert_eq!(desc_resp.status, 200);
        assert_eq!(desc_resp.content_type, "application/proto");
        let desc = DescribeCapabilitiesResponse::decode(desc_resp.body.as_slice()).unwrap();
        assert_eq!(desc.plugin_id, "builtin.web-search");
        assert_eq!(desc.tools.len(), 2);
        assert_eq!(desc.tools[0].name, "vantaloom_web_search");
        assert_eq!(desc.tools[1].name, "vantaloom_web_read");

        // 2. SaveWebSearchSettings via Protobuf binary wire + GetWebSearchSettings via JSON
        let mut save_req = SaveWebSearchSettingsRequest::default();
        save_req.settings = Some(WebSearchSettings {
            channel: "tavily".to_string(),
            endpoints: HashMap::from([("tavily".to_string(), "http://127.0.0.1:9999/search".to_string())]),
            proxy_id: "direct".to_string(),
            ..Default::default()
        });
        save_req.set_keys.insert("tavily".to_string(), "tvly-secret".to_string());
        let mut buf = Vec::new();
        save_req.encode(&mut buf).unwrap();
        let save_resp = app.handle(&RawRequest {
            path: "/vantaloom.plugins.web_search.v1.WebSearchService/SaveWebSearchSettings".to_string(),
            codec: WireCodec::Proto,
            body: buf,
        });
        assert_eq!(save_resp.status, 200);

        let get_resp = app.handle(&RawRequest {
            path: "/vantaloom.plugins.web_search.v1.WebSearchService/GetWebSearchSettings".to_string(),
            codec: WireCodec::Json,
            body: b"{}".to_vec(),
        });
        assert_eq!(get_resp.status, 200);
        let got: GetWebSearchSettingsResponse = serde_json::from_slice(&get_resp.body).unwrap();
        let s = got.settings.unwrap();
        assert_eq!(s.channel, "tavily");
        assert_eq!(s.channels_with_key, vec!["tavily".to_string()]);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
