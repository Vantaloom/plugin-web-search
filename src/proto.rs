use std::collections::HashMap;
use serde::{Deserialize, Serialize};

fn is_empty_str(s: &str) -> bool {
    s.is_empty()
}
fn is_empty_map(m: &HashMap<String, String>) -> bool {
    m.is_empty()
}
fn is_empty_vec<T>(v: &[T]) -> bool {
    v.is_empty()
}
fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}
fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}
fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

/// vantaloom.common.v1.ResourceMeta
#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceMeta {
    #[prost(uint64, tag = "1")]
    #[serde(default, skip_serializing_if = "is_zero_u64", serialize_with = "ser_u64_str", deserialize_with = "de_u64_flex")]
    pub revision: u64,
    #[prost(int64, tag = "2")]
    #[serde(default, skip_serializing_if = "is_zero_i64", serialize_with = "ser_i64_str", deserialize_with = "de_i64_flex")]
    pub updated_at_unix_ms: i64,
    #[prost(string, tag = "3")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub node_id: String,
}

fn ser_u64_str<S: serde::Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&v.to_string())
}

fn ser_i64_str<S: serde::Serializer>(v: &i64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&v.to_string())
}

fn de_u64_flex<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    match v {
        serde_json::Value::Number(n) => n.as_u64().ok_or_else(|| serde::de::Error::custom("invalid u64")),
        serde_json::Value::String(s) => s.parse::<u64>().map_err(serde::de::Error::custom),
        _ => Ok(0),
    }
}

fn de_i64_flex<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    match v {
        serde_json::Value::Number(n) => n.as_i64().ok_or_else(|| serde::de::Error::custom("invalid i64")),
        serde_json::Value::String(s) => s.parse::<i64>().map_err(serde::de::Error::custom),
        _ => Ok(0),
    }
}

/// vantaloom.plugins.web_search.v1.WebSearchSettings
#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebSearchSettings {
    #[prost(string, tag = "1")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub channel: String,
    #[prost(map = "string, string", tag = "2")]
    #[serde(default, skip_serializing_if = "is_empty_map")]
    pub endpoints: HashMap<String, String>,
    #[prost(string, tag = "3")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub engine: String,
    #[prost(int32, tag = "4")]
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub max_results: i32,
    #[prost(string, tag = "5")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub proxy_id: String,
    #[prost(string, repeated, tag = "6")]
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub channels_with_key: Vec<String>,
    #[prost(bool, tag = "7")]
    #[serde(default, skip_serializing_if = "is_false")]
    pub github_token_set: bool,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetWebSearchSettingsRequest {}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetWebSearchSettingsResponse {
    #[prost(message, optional, tag = "1")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<WebSearchSettings>,
    #[prost(message, optional, tag = "2")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<ResourceMeta>,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveWebSearchSettingsRequest {
    #[prost(message, optional, tag = "2")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<WebSearchSettings>,
    #[prost(map = "string, string", tag = "3")]
    #[serde(default, skip_serializing_if = "is_empty_map")]
    pub set_keys: HashMap<String, String>,
    #[prost(string, repeated, tag = "4")]
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub clear_keys: Vec<String>,
    #[prost(string, tag = "5")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub set_github_token: String,
    #[prost(bool, tag = "6")]
    #[serde(default, skip_serializing_if = "is_false")]
    pub clear_github_token: bool,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveWebSearchSettingsResponse {
    #[prost(message, optional, tag = "1")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<WebSearchSettings>,
    #[prost(message, optional, tag = "2")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<ResourceMeta>,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    #[prost(string, tag = "1")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub query: String,
    #[prost(int32, tag = "2")]
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub count: i32,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    #[prost(string, tag = "1")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub title: String,
    #[prost(string, tag = "2")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub url: String,
    #[prost(string, tag = "3")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub snippet: String,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    #[prost(message, repeated, tag = "1")]
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub results: Vec<SearchResult>,
    #[prost(string, tag = "2")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub label: String,
    #[prost(string, tag = "3")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub text: String,
}

/// vantaloom.harness.v1.CapabilityToolDescriptor
#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityToolDescriptor {
    #[prost(string, tag = "1")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub name: String,
    #[prost(string, tag = "2")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub title: String,
    #[prost(string, tag = "3")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub description: String,
    #[prost(string, tag = "4")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub input_schema_json: String,
    #[prost(int32, tag = "5")]
    #[serde(default, skip_serializing_if = "is_zero_i32", serialize_with = "ser_risk_level", deserialize_with = "de_risk_level")]
    pub risk_level: i32,
    #[prost(bool, tag = "6")]
    #[serde(default, skip_serializing_if = "is_false")]
    pub read_only: bool,
    #[prost(bool, tag = "7")]
    #[serde(default, skip_serializing_if = "is_false")]
    pub parallel_safe: bool,
    #[prost(int32, tag = "8")]
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub supersede_order: i32,
    #[prost(string, tag = "9")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub owner_plugin_id: String,
}

fn ser_risk_level<S: serde::Serializer>(v: &i32, s: S) -> Result<S::Ok, S::Error> {
    let name = match *v {
        1 => "CAPABILITY_RISK_LEVEL_READ_ONLY",
        2 => "CAPABILITY_RISK_LEVEL_WORKSPACE_WRITE",
        3 => "CAPABILITY_RISK_LEVEL_EXTERNAL_NETWORK",
        4 => "CAPABILITY_RISK_LEVEL_SYSTEM_EXEC",
        5 => "CAPABILITY_RISK_LEVEL_DESTRUCTIVE",
        _ => "CAPABILITY_RISK_LEVEL_UNSPECIFIED",
    };
    s.serialize_str(name)
}

fn de_risk_level<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    match v {
        serde_json::Value::Number(n) => Ok(n.as_i64().unwrap_or(0) as i32),
        serde_json::Value::String(s) => Ok(match s.as_str() {
            "CAPABILITY_RISK_LEVEL_READ_ONLY" => 1,
            "CAPABILITY_RISK_LEVEL_WORKSPACE_WRITE" => 2,
            "CAPABILITY_RISK_LEVEL_EXTERNAL_NETWORK" => 3,
            "CAPABILITY_RISK_LEVEL_SYSTEM_EXEC" => 4,
            "CAPABILITY_RISK_LEVEL_DESTRUCTIVE" => 5,
            _ => 0,
        }),
        _ => Ok(0),
    }
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DescribeCapabilitiesRequest {}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DescribeCapabilitiesResponse {
    #[prost(string, tag = "1")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub plugin_id: String,
    #[prost(string, tag = "2")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub plugin_version: String,
    #[prost(message, repeated, tag = "3")]
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub tools: Vec<CapabilityToolDescriptor>,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvokeCapabilityToolRequest {
    #[prost(string, tag = "2")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub conversation_id: String,
    #[prost(string, tag = "3")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub session_id: String,
    #[prost(string, tag = "4")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub tool_call_id: String,
    #[prost(string, tag = "7")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub tool_name: String,
    #[prost(string, tag = "8")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub arguments_json: String,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvokeCapabilityToolResponse {
    #[prost(string, tag = "1")]
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub content_text: String,
    #[prost(bool, tag = "2")]
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_error: bool,
}
