use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HttpAdapterSpec {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub config_fields: Vec<HttpConfigField>,
    pub endpoints: BTreeMap<String, HttpEndpointSpec>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HttpConfigField {
    pub key: String,
    pub label: String,
    pub secret: bool,
    pub required: bool,
    pub placeholder: String,
    pub default_value: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct HttpEndpointSpec {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub query: BTreeMap<String, String>,
    pub body: Option<String>,
    pub content_type: Option<String>,
    pub extract: ResponseExtractor,
}

impl Default for HttpEndpointSpec {
    fn default() -> Self {
        Self {
            method: "GET".to_owned(),
            url: String::new(),
            headers: BTreeMap::new(),
            query: BTreeMap::new(),
            body: None,
            content_type: None,
            extract: ResponseExtractor::default(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ResponseExtractor {
    pub list_path: String,
    pub fields: BTreeMap<String, FieldMapping>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldMapping {
    pub path: String,
    pub join_with: Option<String>,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub between_start: Option<String>,
    pub between_end: Option<String>,
    pub default_value: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EndpointTestReport {
    pub ok: bool,
    pub method: String,
    pub rendered_url: String,
    pub status: Option<u16>,
    pub elapsed_ms: u64,
    pub response_preview: String,
    pub extracted: Vec<Value>,
    pub error: Option<String>,
}

pub fn render_template(template: &str, vars: &BTreeMap<String, String>, config: &Value) -> String {
    let mut output = String::with_capacity(template.len());
    let mut remaining = template;
    while let Some(open) = remaining.find("{{") {
        output.push_str(&remaining[..open]);
        let after_open = &remaining[open + 2..];
        let Some(close) = after_open.find("}}") else {
            output.push_str(&remaining[open..]);
            return output;
        };
        let expression = after_open[..close].trim();
        let (encode, key) = expression
            .strip_prefix("urlencode:")
            .map_or((false, expression), |key| (true, key.trim()));
        if let Some(value) = template_value(key, vars, config) {
            if encode {
                percent_encode(value.as_bytes(), &mut output);
            } else {
                output.push_str(&value);
            }
        }
        remaining = &after_open[close + 2..];
    }
    output.push_str(remaining);
    output
}

pub fn redact_secrets(text: &str, spec: &HttpAdapterSpec, config: &Value) -> String {
    let mut secrets = spec
        .config_fields
        .iter()
        .filter(|field| field.secret)
        .filter_map(|field| config_value(config, &field.key))
        .filter(|secret| !secret.is_empty())
        .collect::<Vec<_>>();
    let encoded_secrets = secrets
        .iter()
        .filter_map(|secret| {
            let mut encoded = String::with_capacity(secret.len());
            percent_encode(secret.as_bytes(), &mut encoded);
            (encoded != *secret).then_some(encoded)
        })
        .collect::<Vec<_>>();
    secrets.extend(encoded_secrets);
    secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    secrets.dedup();
    secrets.into_iter().fold(text.to_owned(), |text, secret| {
        text.replace(&secret, "[已隐藏]")
    })
}

pub fn jsonpath_query<'a>(root: &'a Value, expr: &str) -> Vec<&'a Value> {
    let Some(steps) = parse_jsonpath(expr) else {
        return Vec::new();
    };
    let mut current = vec![root];
    for step in steps {
        let mut next = Vec::new();
        for value in current {
            match &step {
                PathStep::Property(name) => {
                    if let Some(child) = value.get(name) {
                        next.push(child);
                    }
                }
                PathStep::Index(index) => {
                    if let Some(child) = value.as_array().and_then(|array| array.get(*index)) {
                        next.push(child);
                    }
                }
                PathStep::Wildcard => match value {
                    Value::Array(array) => next.extend(array.iter()),
                    Value::Object(object) => next.extend(object.values()),
                    _ => {}
                },
                PathStep::RecursiveProperty(name) => collect_recursive(value, name, &mut next),
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }
    current
}

pub fn validate_spec(spec: &HttpAdapterSpec) -> anyhow::Result<()> {
    if spec.id.trim().is_empty() {
        bail!("适配器 ID 不能为空");
    }
    if spec.name.trim().is_empty() {
        bail!("适配器名称不能为空");
    }
    if spec.endpoints.is_empty() {
        bail!("至少需要配置一个 endpoint");
    }
    for (capability, endpoint) in &spec.endpoints {
        let method = endpoint.method.trim().to_ascii_uppercase();
        if !matches!(method.as_str(), "GET" | "POST" | "PUT") {
            bail!("endpoint {capability} 的 method 不受支持");
        }
        let rendered = replace_template_placeholders(&endpoint.url);
        if !(rendered.starts_with("http://") || rendered.starts_with("https://")) {
            bail!("endpoint {capability} 的 URL 必须以 http:// 或 https:// 开头");
        }
    }
    Ok(())
}

pub fn extract_records(body_text: &str, extract: &ResponseExtractor) -> anyhow::Result<Vec<Value>> {
    let parsed = serde_json::from_str::<Value>(body_text).ok();
    let body = parsed.unwrap_or_else(|| Value::String(body_text.to_owned()));
    let records = if extract.list_path.trim().is_empty() {
        vec![&body]
    } else {
        jsonpath_query(&body, &extract.list_path)
            .into_iter()
            .flat_map(|value| match value {
                Value::Array(items) => items.iter().collect::<Vec<_>>(),
                _ => vec![value],
            })
            .collect()
    };
    Ok(records
        .into_iter()
        .map(|record| map_record(record, extract))
        .collect())
}

pub async fn execute_endpoint(
    spec: &HttpAdapterSpec,
    capability: &str,
    vars: &BTreeMap<String, String>,
    config: &Value,
) -> anyhow::Result<Vec<Value>> {
    validate_spec(spec)?;
    let endpoint = spec
        .endpoints
        .get(capability)
        .with_context(|| format!("未配置 endpoint: {capability}"))?;
    let response = send_endpoint(spec, endpoint, vars, config)
        .await
        .map_err(|error| anyhow!(redact_secrets(&format!("{error:#}"), spec, config)))?;
    if !response.status.is_success() {
        bail!("HTTP 请求失败，状态码 {}", response.status.as_u16());
    }
    extract_records(&response.body, &endpoint.extract)
}

pub async fn test_endpoint(
    spec: &HttpAdapterSpec,
    capability: &str,
    vars: &BTreeMap<String, String>,
    config: &Value,
) -> EndpointTestReport {
    let started = Instant::now();
    let endpoint = spec.endpoints.get(capability);
    let method = endpoint
        .map(|endpoint| endpoint.method.trim().to_ascii_uppercase())
        .unwrap_or_default();
    let rendered_url = endpoint
        .map(|endpoint| render_template(&endpoint.url, vars, config))
        .unwrap_or_default();
    let mut report = EndpointTestReport {
        ok: false,
        method,
        rendered_url: redact_secrets(&rendered_url, spec, config),
        status: None,
        elapsed_ms: 0,
        response_preview: String::new(),
        extracted: Vec::new(),
        error: None,
    };
    let result = async {
        validate_spec(spec)?;
        let endpoint = endpoint.with_context(|| format!("未配置 endpoint: {capability}"))?;
        let response = send_endpoint(spec, endpoint, vars, config).await?;
        report.status = Some(response.status.as_u16());
        report.response_preview = redact_secrets(&response.body, spec, config)
            .chars()
            .take(1200)
            .collect();
        if !response.status.is_success() {
            bail!("HTTP 请求失败，状态码 {}", response.status.as_u16());
        }
        report.extracted = extract_records(&response.body, &endpoint.extract)?;
        Ok::<(), anyhow::Error>(())
    }
    .await;
    report.ok = result.is_ok();
    report.error = result
        .err()
        .map(|error| redact_secrets(&format!("{error:#}"), spec, config));
    report.elapsed_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
    report
}

struct EndpointResponse {
    status: reqwest::StatusCode,
    body: String,
}

async fn send_endpoint(
    spec: &HttpAdapterSpec,
    endpoint: &HttpEndpointSpec,
    vars: &BTreeMap<String, String>,
    config: &Value,
) -> anyhow::Result<EndpointResponse> {
    let method = endpoint.method.trim().to_ascii_uppercase();
    let method = reqwest::Method::from_bytes(method.as_bytes()).context("无效的 HTTP method")?;
    let url = render_template(&endpoint.url, vars, config);
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        bail!("渲染后的 URL 必须以 http:// 或 https:// 开头");
    }
    let mut request = crate::http::client()
        .request(method, &url)
        .timeout(REQUEST_TIMEOUT);
    for (key, value) in &endpoint.headers {
        let key = render_template(key, vars, config);
        let value = render_template(value, vars, config);
        request = request.header(key, value);
    }
    let query = endpoint
        .query
        .iter()
        .map(|(key, value)| {
            (
                render_template(key, vars, config),
                render_template(value, vars, config),
            )
        })
        .collect::<Vec<_>>();
    if !query.is_empty() {
        request = request.query(&query);
    }
    if let Some(content_type) = &endpoint.content_type {
        request = request.header(
            reqwest::header::CONTENT_TYPE,
            render_template(content_type, vars, config),
        );
    }
    if let Some(body) = &endpoint.body {
        request = request.body(render_template(body, vars, config));
    }
    let mut response = request.send().await.context("发送 HTTP 请求失败")?;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        bail!("响应超过 4 MiB 限制");
    }
    let status = response.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.context("读取 HTTP 响应失败")? {
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            bail!("响应超过 4 MiB 限制");
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = String::from_utf8_lossy(&bytes).into_owned();
    Ok(EndpointResponse { status, body })
}

fn map_record(record: &Value, extract: &ResponseExtractor) -> Value {
    let mut output = serde_json::Map::new();
    for (key, mapping) in &extract.fields {
        let matches = if mapping.path.trim().is_empty() {
            vec![record]
        } else {
            jsonpath_query(record, &mapping.path)
        };
        let mut values = matches
            .into_iter()
            .filter_map(|value| mapping_value(value, mapping))
            .collect::<Vec<_>>();
        let result = if values.is_empty() {
            mapping.default_value.clone()
        } else if let Some(join_with) = &mapping.join_with {
            Some(values.join(join_with))
        } else {
            Some(values.remove(0))
        };
        if let Some(result) = result {
            output.insert(key.clone(), Value::String(result));
        }
    }
    if extract.fields.is_empty() {
        record.clone()
    } else {
        Value::Object(output)
    }
}

fn mapping_value(value: &Value, mapping: &FieldMapping) -> Option<String> {
    let mut text = match value {
        Value::Null => return None,
        Value::String(value) => value.clone(),
        Value::Number(value) => value.to_string(),
        Value::Bool(value) => value.to_string(),
        _ => serde_json::to_string(value).ok()?,
    };
    if let (Some(start), Some(end)) = (&mapping.between_start, &mapping.between_end) {
        let start_at = text.find(start)? + start.len();
        let end_at = text[start_at..].find(end)? + start_at;
        text = text[start_at..end_at].to_owned();
    }
    if let Some(prefix) = &mapping.prefix {
        text.insert_str(0, prefix);
    }
    if let Some(suffix) = &mapping.suffix {
        text.push_str(suffix);
    }
    Some(text)
}

fn template_value<'a>(
    key: &str,
    vars: &'a BTreeMap<String, String>,
    config: &'a Value,
) -> Option<String> {
    if let Some(key) = key.strip_prefix("config.") {
        config_value(config, key)
    } else {
        vars.get(key).cloned()
    }
}

fn config_value(config: &Value, key: &str) -> Option<String> {
    let value = key
        .split('.')
        .try_fold(config, |value, part| value.get(part))?;
    match value {
        Value::Null => None,
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => Some(value.to_string()),
        Value::Bool(value) => Some(value.to_string()),
        _ => Some(value.to_string()),
    }
}

fn percent_encode(bytes: &[u8], output: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in bytes {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~') {
            output.push(*byte as char);
        } else {
            output.push('%');
            output.push(HEX[(*byte >> 4) as usize] as char);
            output.push(HEX[(*byte & 0x0f) as usize] as char);
        }
    }
}

fn replace_template_placeholders(template: &str) -> String {
    let mut output = String::with_capacity(template.len());
    let mut remaining = template;
    while let Some(open) = remaining.find("{{") {
        output.push_str(&remaining[..open]);
        let after_open = &remaining[open + 2..];
        let Some(close) = after_open.find("}}") else {
            output.push_str(&remaining[open..]);
            return output;
        };
        output.push_str("placeholder");
        remaining = &after_open[close + 2..];
    }
    output.push_str(remaining);
    output
}

#[derive(Clone)]
enum PathStep {
    Property(String),
    Index(usize),
    Wildcard,
    RecursiveProperty(String),
}

fn parse_jsonpath(expression: &str) -> Option<Vec<PathStep>> {
    let expression = expression.trim();
    if expression.is_empty() {
        return None;
    }
    let bytes = expression.as_bytes();
    let mut index = usize::from(bytes.first() == Some(&b'$'));
    let mut steps = Vec::new();
    while index < bytes.len() {
        match bytes[index] {
            b'.' => {
                index += 1;
                let recursive = bytes.get(index) == Some(&b'.');
                if recursive {
                    index += 1;
                }
                let start = index;
                while index < bytes.len() && !matches!(bytes[index], b'.' | b'[') {
                    index += 1;
                }
                if start == index {
                    return None;
                }
                let name = expression.get(start..index)?.to_owned();
                steps.push(if recursive {
                    PathStep::RecursiveProperty(name)
                } else {
                    PathStep::Property(name)
                });
            }
            b'[' => {
                index += 1;
                if bytes.get(index) == Some(&b'*') {
                    index += 1;
                    if bytes.get(index) != Some(&b']') {
                        return None;
                    }
                    index += 1;
                    steps.push(PathStep::Wildcard);
                    continue;
                }
                let Some(&first) = bytes.get(index) else {
                    return None;
                };
                if first == b'\'' || first == b'"' {
                    index += 1;
                    let start = index;
                    while index < bytes.len() && bytes[index] != first {
                        if bytes[index] == b'\\' {
                            return None;
                        }
                        index += 1;
                    }
                    if index >= bytes.len() || bytes.get(index + 1) != Some(&b']') {
                        return None;
                    }
                    let name = expression.get(start..index)?.to_owned();
                    index += 2;
                    steps.push(PathStep::Property(name));
                } else {
                    let start = index;
                    while index < bytes.len() && bytes[index].is_ascii_digit() {
                        index += 1;
                    }
                    if start == index || bytes.get(index) != Some(&b']') {
                        return None;
                    }
                    let item_index = expression.get(start..index)?.parse().ok()?;
                    index += 1;
                    steps.push(PathStep::Index(item_index));
                }
            }
            _ => {
                let start = index;
                while index < bytes.len() && !matches!(bytes[index], b'.' | b'[') {
                    index += 1;
                }
                let name = expression.get(start..index)?.to_owned();
                if name.is_empty() {
                    return None;
                }
                steps.push(PathStep::Property(name));
            }
        }
    }
    Some(steps)
}

fn collect_recursive<'a>(value: &'a Value, name: &str, output: &mut Vec<&'a Value>) {
    match value {
        Value::Object(object) => {
            if let Some(found) = object.get(name) {
                output.push(found);
            }
            for child in object.values() {
                collect_recursive(child, name, output);
            }
        }
        Value::Array(array) => {
            for child in array {
                collect_recursive(child, name, output);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_variables_and_urlencodes_utf8() {
        let vars = BTreeMap::from([("query".to_owned(), "周杰伦 & Co".to_owned())]);
        let config = serde_json::json!({"token": "a b"});
        assert_eq!(
            render_template(
                "?q={{urlencode:query}}&token={{urlencode:config.token}}",
                &vars,
                &config
            ),
            "?q=%E5%91%A8%E6%9D%B0%E4%BC%A6%20%26%20Co&token=a%20b"
        );
        assert_eq!(render_template("{{config.token}}", &vars, &config), "a b");
    }

    #[test]
    fn redacts_secret_configuration_values() {
        let spec = HttpAdapterSpec {
            config_fields: vec![HttpConfigField {
                key: "token".to_owned(),
                secret: true,
                ..HttpConfigField::default()
            }],
            ..HttpAdapterSpec::default()
        };
        let config = serde_json::json!({"token": "secret-value"});
        assert_eq!(
            redact_secrets("Bearer secret-value", &spec, &config),
            "Bearer [已隐藏]"
        );
    }

    #[test]
    fn queries_jsonpath_variants() {
        let root = serde_json::json!({
            "data": {"songs": [{"title": "one", "artists": [{"name": "A"}]}, {"title": "two"}]},
            "foo-bar": {"foo": "bracket"},
            "nested": {"title": "deep"}
        });
        assert_eq!(jsonpath_query(&root, "$.data.songs").len(), 1);
        assert_eq!(
            jsonpath_query(&root, "data.songs[0].title")[0],
            &Value::String("one".to_owned())
        );
        assert_eq!(jsonpath_query(&root, "$.data.songs[*].title").len(), 2);
        assert_eq!(jsonpath_query(&root, "$..title").len(), 3);
        assert_eq!(jsonpath_query(&root, "$['foo-bar'].foo").len(), 1);
        assert!(jsonpath_query(&root, "$.broken[").is_empty());
    }

    #[test]
    fn extracts_nested_records_and_joins_values() {
        let extract = ResponseExtractor {
            list_path: "$.data.songs".to_owned(),
            fields: BTreeMap::from([
                (
                    "title".to_owned(),
                    FieldMapping {
                        path: "$.name".to_owned(),
                        ..FieldMapping::default()
                    },
                ),
                (
                    "artist".to_owned(),
                    FieldMapping {
                        path: "$.artists[*].name".to_owned(),
                        join_with: Some(" / ".to_owned()),
                        ..FieldMapping::default()
                    },
                ),
            ]),
        };
        let records = extract_records(
            r#"{"data":{"songs":[{"name":"Track","artists":[{"name":"A"},{"name":"B"}]},{"name":"Next","artists":[]}]}}"#,
            &extract,
        )
        .unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0]["artist"], "A / B");
        assert_eq!(records[1]["title"], "Next");
    }

    #[test]
    fn extracts_delimited_plain_text() {
        let extract = ResponseExtractor {
            fields: BTreeMap::from([(
                "lyric".to_owned(),
                FieldMapping {
                    path: "$".to_owned(),
                    between_start: Some("<body>".to_owned()),
                    between_end: Some("</body>".to_owned()),
                    ..FieldMapping::default()
                },
            )]),
            ..ResponseExtractor::default()
        };
        let records = extract_records("<html><body>[00:01]Line</body></html>", &extract).unwrap();
        assert_eq!(records[0]["lyric"], "[00:01]Line");
    }

    #[test]
    fn validates_endpoint_identity_method_and_url() {
        let mut spec = HttpAdapterSpec {
            id: "test".to_owned(),
            name: "Test".to_owned(),
            ..HttpAdapterSpec::default()
        };
        assert!(validate_spec(&spec).is_err());
        spec.endpoints.insert(
            "searchSongs".to_owned(),
            HttpEndpointSpec {
                url: "https://example.com/search?q={{query}}".to_owned(),
                ..HttpEndpointSpec::default()
            },
        );
        assert!(validate_spec(&spec).is_ok());
        spec.endpoints.get_mut("searchSongs").unwrap().method = "DELETE".to_owned();
        assert!(validate_spec(&spec).is_err());
    }
}
