use std::time::Duration;
use base64::Engine as _;
use serde::Deserialize;

use crate::http_server::PluginEnv;

pub trait VaultClient: Send + Sync {
    fn list_keys(&self, namespace: &str) -> Result<Vec<String>, String>;
    fn get_secret(&self, namespace: &str, key: &str) -> Result<Option<String>, String>;
    fn put_secret(&self, namespace: &str, key: &str, plaintext: &str) -> Result<(), String>;
    fn delete_secret(&self, namespace: &str, key: &str) -> Result<(), String>;
}

pub trait KernelCapabilities: Send + Sync {
    fn fetch_vmh_status(&self) -> Option<VmhStatus>;
    fn resolve_proxy(&self, proxy_id: &str) -> Result<Option<String>, String>;
}

#[derive(Clone, Debug)]
pub struct VmhStatus {
    pub search_url: String,
    pub token: String,
}

pub struct HttpKernelClient {
    env: PluginEnv,
    agent: ureq::Agent,
}

impl HttpKernelClient {
    pub fn new(env: PluginEnv) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(3))
            .timeout_read(Duration::from_secs(5))
            .build();
        Self { env, agent }
    }

    fn post_json(&self, path: &str, capability: Option<&str>, body: &serde_json::Value, timeout_ms: u64) -> Result<serde_json::Value, String> {
        if self.env.kernel_url.is_empty() {
            return Err("Kernel URL 不可用".to_string());
        }
        let url = format!("{}{}", self.env.kernel_url, path);
        let mut req = self.agent
            .post(&url)
            .timeout(Duration::from_millis(timeout_ms))
            .set("Content-Type", "application/json")
            .set("X-Vantaloom-Internal-Token", &self.env.internal_token)
            .set("X-Vantaloom-Caller-Plugin", &self.env.plugin_id);
        if let Some(cap) = capability {
            req = req.set("X-Vantaloom-Capability", cap);
        }
        match req.send_json(body.clone()) {
            Ok(resp) => resp
                .into_json::<serde_json::Value>()
                .map_err(|e| format!("解析内核响应失败：{e}")),
            Err(ureq::Error::Status(code, resp)) => {
                let text = resp.into_string().unwrap_or_default();
                Err(format!("内核返回 HTTP {code}：{text}"))
            }
            Err(e) => Err(format!("请求内核失败：{e}")),
        }
    }
}

impl VaultClient for HttpKernelClient {
    fn list_keys(&self, namespace: &str) -> Result<Vec<String>, String> {
        let v = self.post_json(
            "/vantaloom.kernel.v1.KernelVaultService/ListVaultSecretKeys",
            None,
            &serde_json::json!({ "namespace": namespace }),
            3000,
        )?;
        let keys = v
            .get("keys")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| s.as_str().map(|t| t.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        Ok(keys)
    }

    fn get_secret(&self, namespace: &str, key: &str) -> Result<Option<String>, String> {
        let v = self.post_json(
            "/vantaloom.kernel.v1.KernelVaultService/GetVaultSecret",
            None,
            &serde_json::json!({ "namespace": namespace, "key": key }),
            3000,
        )?;
        if !v.get("exists").and_then(|x| x.as_bool()).unwrap_or(false) {
            return Ok(None);
        }
        let b64 = v.get("plaintext").and_then(|x| x.as_str()).unwrap_or("");
        let raw = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("解码 Vault 密钥失败：{e}"))?;
        let s = String::from_utf8(raw).unwrap_or_default();
        Ok(Some(s.trim().to_string()))
    }

    fn put_secret(&self, namespace: &str, key: &str, plaintext: &str) -> Result<(), String> {
        let b64 = base64::engine::general_purpose::STANDARD.encode(plaintext.as_bytes());
        self.post_json(
            "/vantaloom.kernel.v1.KernelVaultService/PutVaultSecret",
            None,
            &serde_json::json!({ "namespace": namespace, "key": key, "plaintext": b64 }),
            3000,
        )?;
        Ok(())
    }

    fn delete_secret(&self, namespace: &str, key: &str) -> Result<(), String> {
        self.post_json(
            "/vantaloom.kernel.v1.KernelVaultService/DeleteVaultSecret",
            None,
            &serde_json::json!({ "namespace": namespace, "key": key }),
            3000,
        )?;
        Ok(())
    }
}

impl KernelCapabilities for HttpKernelClient {
    fn fetch_vmh_status(&self) -> Option<VmhStatus> {
        if self.env.kernel_url.is_empty() {
            return None;
        }
        let v = self
            .post_json("/internal/vmh/v1/status", Some("vmh.cloud"), &serde_json::json!({}), 1200)
            .ok()?;
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawVmh {
            #[serde(default)]
            available: bool,
            #[serde(default)]
            search_url: String,
            #[serde(default)]
            token: String,
        }
        let st: RawVmh = serde_json::from_value(v).ok()?;
        if !st.available || st.search_url.trim().is_empty() || st.token.trim().is_empty() {
            return None;
        }
        Some(VmhStatus {
            search_url: st.search_url.trim().to_string(),
            token: st.token.trim().to_string(),
        })
    }

    fn resolve_proxy(&self, proxy_id: &str) -> Result<Option<String>, String> {
        let id = proxy_id.trim();
        if id.is_empty() || id.eq_ignore_ascii_case("direct") {
            return Ok(None);
        }
        if self.env.kernel_url.is_empty() {
            return Err(format!("联网搜索设了网络代理 {id:?}，但网络代理插件没开：开它，或把搜索的代理改成直连"));
        }
        let v = self
            .post_json(
                "/vantaloom.plugins.network_proxy.v1.NetworkProxyService/ResolveLocalProxyEndpoint",
                Some("network.proxy"),
                &serde_json::json!({ "proxyId": id }),
                3000,
            )
            .map_err(|e| format!("解析网络代理 {id:?} 失败：{e}"))?;
        if v.get("direct").and_then(|x| x.as_bool()).unwrap_or(false) {
            return Ok(None);
        }
        let http_proxy = v
            .get("httpProxyUrl")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if http_proxy.is_empty() {
            return Err(format!("网络代理 {id:?} 没给出地址"));
        }
        Ok(Some(http_proxy))
    }
}
