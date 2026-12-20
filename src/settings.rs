use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::http_server::ConnectError;
use crate::kernel_client::{KernelCapabilities, VaultClient};
use crate::proto::{
    GetWebSearchSettingsResponse, ResourceMeta, SaveWebSearchSettingsRequest,
    SaveWebSearchSettingsResponse, WebSearchSettings,
};

pub const VAULT_NAMESPACE: &str = "web-search";
pub const GITHUB_TOKEN_KEY: &str = "github-token";
pub const CHANNELS: [&str; 6] = ["tavily", "bocha", "brave", "serper", "engine", "vmh"];

fn key_name(channel: &str) -> String {
    format!("channel-{channel}")
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSettings {
    #[serde(default)]
    channel: String,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    endpoints: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    engine: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    max_results: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    proxy_id: String,
}

fn is_zero(v: &i32) -> bool {
    *v == 0
}

#[derive(Clone, Debug)]
pub struct ResolvedConfig {
    pub channel: String,
    pub api_key: String,
    pub endpoint: String,
    pub engine: String,
    pub max_results: i32,
    pub github_token: String,
    pub proxy_id: String,
}

pub struct SettingsStore {
    file: PathBuf,
    node_id: String,
    vault: Arc<dyn VaultClient>,
    caps: Arc<dyn KernelCapabilities>,
    rev: AtomicU64,
    mu: Mutex<()>,
}

impl SettingsStore {
    pub fn new(
        data_dir: &str,
        node_id: String,
        vault: Arc<dyn VaultClient>,
        caps: Arc<dyn KernelCapabilities>,
    ) -> Result<Self, String> {
        let dir = PathBuf::from(data_dir).join("web-search");
        fs::create_dir_all(&dir).map_err(|e| format!("create data dir: {e}"))?;
        let node = if node_id.trim().is_empty() {
            "local".to_string()
        } else {
            node_id.trim().to_string()
        };
        Ok(Self {
            file: dir.join("settings.json"),
            node_id: node,
            vault,
            caps,
            rev: AtomicU64::new(1),
            mu: Mutex::new(()),
        })
    }

    fn resource_meta(&self, rev: u64) -> ResourceMeta {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        ResourceMeta {
            revision: rev,
            updated_at_unix_ms: now_ms,
            node_id: self.node_id.clone(),
        }
    }

    fn load(&self) -> Result<StoredSettings, String> {
        match fs::read(&self.file) {
            Ok(raw) => serde_json::from_slice(&raw)
                .map_err(|e| format!("联网搜索的设置文件坏了（{}）：{e}", self.file.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(StoredSettings::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn atomic_write(&self, data: &[u8]) -> Result<(), String> {
        let tmp = self.file.with_extension("json.tmp");
        fs::write(&tmp, data).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.file).map_err(|e| e.to_string())
    }

    fn keys_set(&self) -> Result<HashSet<String>, String> {
        let keys = self
            .vault
            .list_keys(VAULT_NAMESPACE)
            .map_err(|e| format!("读 Vault 失败：{e}"))?;
        Ok(keys.into_iter().collect())
    }

    fn secret(&self, key: &str) -> Result<String, String> {
        let val = self
            .vault
            .get_secret(VAULT_NAMESPACE, key)
            .map_err(|e| format!("读 Vault 失败：{e}"))?;
        Ok(val.unwrap_or_default())
    }

    fn view(&self, st: &StoredSettings) -> Result<WebSearchSettings, String> {
        let keys = self.keys_set()?;
        let mut channels_with_key = Vec::new();
        for &c in &CHANNELS {
            if c == "vmh" {
                if self.caps.fetch_vmh_status().is_some() {
                    channels_with_key.push("vmh".to_string());
                }
                continue;
            }
            if keys.contains(&key_name(c)) {
                channels_with_key.push(c.to_string());
            }
        }
        Ok(WebSearchSettings {
            channel: st.channel.clone(),
            endpoints: st.endpoints.clone(),
            engine: st.engine.clone(),
            max_results: st.max_results,
            proxy_id: st.proxy_id.clone(),
            channels_with_key,
            github_token_set: keys.contains(GITHUB_TOKEN_KEY),
        })
    }

    pub fn get_settings(&self) -> Result<GetWebSearchSettingsResponse, ConnectError> {
        let st = {
            let _g = self.mu.lock().unwrap();
            self.load().map_err(ConnectError::internal)?
        };
        let v = self.view(&st).map_err(ConnectError::unavailable)?;
        Ok(GetWebSearchSettingsResponse {
            settings: Some(v),
            resource: Some(self.resource_meta(self.rev.load(Ordering::Relaxed))),
        })
    }

    pub fn save_settings(
        &self,
        req: SaveWebSearchSettingsRequest,
    ) -> Result<SaveWebSearchSettingsResponse, ConnectError> {
        let inp = req.settings.unwrap_or_default();
        let channel = inp.channel.trim().to_string();
        let engine = inp.engine.trim().to_string();
        let max_results = inp.max_results;
        let proxy_id = inp.proxy_id.trim().to_string();

        if !channel.is_empty() && !CHANNELS.contains(&channel.as_str()) {
            return Err(ConnectError::invalid_argument(format!("未知搜索渠道 {channel:?}")));
        }
        if !engine.is_empty() && engine != "bing" && engine != "duckduckgo" {
            return Err(ConnectError::invalid_argument(format!(
                "搜索引擎只有 bing / duckduckgo，不是 {engine:?}"
            )));
        }
        if !(0..=20).contains(&max_results) {
            return Err(ConnectError::invalid_argument("每次返回条数在 0–20 之间"));
        }

        let mut endpoints = HashMap::new();
        for (c, e) in inp.endpoints {
            let e_trim = e.trim();
            if e_trim.is_empty() {
                continue;
            }
            if !CHANNELS.contains(&c.as_str()) || c == "engine" || c == "vmh" {
                return Err(ConnectError::invalid_argument(format!("渠道 {c:?} 没有地址可填")));
            }
            if !e_trim.starts_with("http://") && !e_trim.starts_with("https://") {
                return Err(ConnectError::invalid_argument(format!(
                    "{c} 的地址要以 http:// 或 https:// 开头"
                )));
            }
            endpoints.insert(c, e_trim.trim_end_matches('/').to_string());
        }

        for (c, key) in req.set_keys {
            let k_trim = key.trim();
            if k_trim.is_empty() {
                continue;
            }
            if !CHANNELS.contains(&c.as_str()) || c == "engine" || c == "vmh" {
                return Err(ConnectError::invalid_argument(format!("渠道 {c:?} 没有 Key 可填")));
            }
            self.vault
                .put_secret(VAULT_NAMESPACE, &key_name(&c), k_trim)
                .map_err(|e| ConnectError::unavailable(format!("存 Key 失败：{e}")))?;
        }
        for c in req.clear_keys {
            self.vault
                .delete_secret(VAULT_NAMESPACE, &key_name(&c))
                .map_err(|e| ConnectError::unavailable(format!("清 Key 失败：{e}")))?;
        }
        let gh = req.set_github_token.trim();
        if !gh.is_empty() {
            self.vault
                .put_secret(VAULT_NAMESPACE, GITHUB_TOKEN_KEY, gh)
                .map_err(|e| ConnectError::unavailable(format!("存 GitHub Token 失败：{e}")))?;
        }
        if req.clear_github_token {
            self.vault
                .delete_secret(VAULT_NAMESPACE, GITHUB_TOKEN_KEY)
                .map_err(|e| ConnectError::unavailable(format!("清 GitHub Token 失败：{e}")))?;
        }

        let st = StoredSettings {
            channel,
            endpoints,
            engine,
            max_results,
            proxy_id,
        };
        let raw = serde_json::to_vec_pretty(&st).map_err(|e| ConnectError::internal(e.to_string()))?;
        {
            let _g = self.mu.lock().unwrap();
            self.atomic_write(&raw).map_err(ConnectError::internal)?;
        }
        let v = self.view(&st).map_err(ConnectError::unavailable)?;
        let rev = self.rev.fetch_add(1, Ordering::Relaxed) + 1;
        Ok(SaveWebSearchSettingsResponse {
            settings: Some(v),
            resource: Some(self.resource_meta(rev)),
        })
    }

    pub fn resolve(&self) -> Result<ResolvedConfig, SearchError> {
        let st = {
            let _g = self.mu.lock().unwrap();
            self.load().map_err(SearchError::Other)?
        };
        let mut endpoint = st.endpoints.get(&st.channel).cloned().unwrap_or_default();
        let mut api_key = String::new();
        if st.channel == "vmh" {
            let Some(vmh) = self.caps.fetch_vmh_status() else {
                return Err(SearchError::Setup(
                    "VMH 联网搜索当前不可用：请确认已安装启用 official.vmh 且已登录 Hub 账号".to_string(),
                ));
            };
            endpoint = vmh.search_url;
            api_key = vmh.token;
        } else if !st.channel.is_empty() && st.channel != "engine" {
            api_key = self.secret(&key_name(&st.channel)).map_err(SearchError::Other)?;
        }
        let github_token = self.secret(GITHUB_TOKEN_KEY).map_err(SearchError::Other)?;
        Ok(ResolvedConfig {
            channel: st.channel,
            api_key,
            endpoint,
            engine: st.engine,
            max_results: st.max_results,
            github_token,
            proxy_id: st.proxy_id,
        })
    }

    pub fn resolve_proxy(&self, proxy_id: &str) -> Result<Option<String>, SearchError> {
        self.caps.resolve_proxy(proxy_id).map_err(SearchError::Setup)
    }
}

#[derive(Debug)]
pub enum SearchError {
    Setup(String),
    NoResults(String),
    Other(String),
}

impl SearchError {
    pub fn message(&self) -> &str {
        match self {
            SearchError::Setup(s) | SearchError::NoResults(s) | SearchError::Other(s) => s,
        }
    }
}
