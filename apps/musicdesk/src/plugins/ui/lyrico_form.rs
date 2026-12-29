use super::{config_field_secret, config_field_text, config_field_title, config_fields};
use anyhow::{Result, bail};
use serde_json::Value;

pub(super) fn title<'a>(key: &'a str, field: &'a Value) -> &'a str {
    text(&field["title"]).unwrap_or_else(|| config_field_title(key, field))
}

pub(super) fn text(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty())
}

pub(super) fn update_url(manifest: &Value) -> Option<&str> {
    let raw = text(&manifest["updateUrl"])?;
    let (scheme, authority) = raw.split_once("://")?;
    let url = reqwest::Url::parse(raw).ok()?;
    if !scheme.eq_ignore_ascii_case(url.scheme())
        || authority.starts_with(['/', '?', '#'])
        || raw.contains('\\')
        || raw.chars().any(char::is_whitespace)
    {
        return None;
    }
    crate::plugins::install::validate_download_url(&url).ok()?;
    (url.has_host() && url.fragment().is_none()).then_some(raw)
}

pub(super) fn options(field: &Value) -> impl Iterator<Item = (&str, &str, Option<&str>)> {
    field["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| {
            let value = option["value"].as_str()?;
            let label = text(&option["label"]).unwrap_or(value);
            Some((value, label, text(&option["summary"])))
        })
}

pub(super) fn prepare(manifest: &Value, config: &mut Value) {
    let Some(values) = config.as_object_mut() else {
        return;
    };
    for (key, field) in config_fields(manifest) {
        if field["type"] == "markdown" {
            values.remove(key);
            continue;
        }
        let value = values
            .entry(key)
            .or_insert_with(|| field["defaultValue"].clone());
        if value.is_null() && field["type"] == "switch" {
            *value = Value::String("false".into());
        }
    }
}

pub(super) fn visible(field: &Value, lookup: impl Fn(&str) -> Option<String>) -> bool {
    let rule = &field["dependency"];
    rule.is_null() || evaluate(rule, &lookup, 0) == Some(true)
}

// Invalid conditions must stay invalid under "not". Only read the referenced value,
// never recurse through the referenced field's own visibility rules.
fn evaluate(rule: &Value, lookup: &impl Fn(&str) -> Option<String>, depth: usize) -> Option<bool> {
    let rule = rule.as_object()?;
    if depth >= 32 || rule.len() != 1 {
        return None;
    }
    let (op, arg) = rule.iter().next()?;
    match op.as_str() {
        "match" => {
            let key = arg["key"].as_str().filter(|k| !k.is_empty())?;
            let expected = &arg["value"];
            if !matches!(
                expected,
                Value::String(_) | Value::Bool(_) | Value::Number(_)
            ) {
                return None;
            }
            Some(lookup(key)? == config_field_text(expected))
        }
        "and" | "or" => {
            let conditions = arg["conditions"]
                .as_array()
                .filter(|items| !items.is_empty())?;
            let all = op == "and";
            let mut result = all;
            for child in conditions {
                let matches = evaluate(child, lookup, depth + 1)?;
                result = if all {
                    result && matches
                } else {
                    result || matches
                };
            }
            Some(result)
        }
        "not" => Some(!evaluate(&arg["condition"], lookup, depth + 1)?),
        _ => None,
    }
}

pub(super) fn collect(
    manifest: &Value,
    mut config: Value,
    baseline: &Value,
    input: impl Fn(&str) -> Option<String>,
) -> Result<Value> {
    prepare(manifest, &mut config);
    // Merge every field before validation: a dependency may follow its consumer.
    let mut declared = std::collections::HashSet::new();
    for (key, field) in config_fields(manifest) {
        if field["type"] == "markdown" {
            continue;
        }
        declared.insert(key);
        if let Some(value) = input(key)
            && value != config_field_text(&baseline[key])
        {
            config[key] = Value::String(value);
        }
    }
    for (key, field) in config_fields(manifest) {
        if field["type"] == "markdown"
            || !visible(field, |k| {
                declared.contains(k).then(|| config_field_text(&config[k]))
            })
        {
            continue;
        }
        let title = title(key, field);
        let value = &config[key];
        if value.is_object()
            || value.is_array()
            || (config_field_secret(field) && !value.is_null() && !value.is_string())
        {
            bail!("「{title}」必须是文本");
        }
        let current = config_field_text(value);
        if current.trim().is_empty() {
            if field["required"].as_bool().unwrap_or(false) {
                bail!("请填写必填项「{title}」");
            }
            continue;
        }
        match field["type"].as_str() {
            Some("number") if !current.trim().parse::<f64>().is_ok_and(f64::is_finite) => {
                bail!("「{title}」必须是数字");
            }
            Some("switch") if !matches!(current.as_str(), "true" | "false") => {
                bail!("「{title}」必须是 true 或 false");
            }
            Some("dropdown") if !options(field).any(|(value, _, _)| value == current) => {
                bail!("请为「{title}」选择有效选项");
            }
            _ => {}
        }
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::{collect, options, prepare, update_url, visible};
    use serde_json::json;

    #[test]
    fn nested_rules_use_merged_values_and_ignore_hidden_required_fields() {
        let manifest = json!({"configFields":[
            {"key":"key","title":"访问密钥","type":"password","required":true,
                "dependency":{"and":{"conditions":[
                    {"match":{"key":"enabled","value":"true"}},
                    {"or":{"conditions":[
                        {"match":{"key":"mode","value":"manual"}},
                        {"not":{"condition":{"match":{"key":"mode","value":"auto"}}}}
                    ]}}
                ]}}},
            {"key":"mode","type":"dropdown","defaultValue":"auto",
                "options":[{"value":"auto","label":"自动"},{"value":"manual","label":"手动","summary":"指定来源"}]},
            {"key":"enabled","type":"switch","defaultValue":"false"}
        ]});
        let mut baseline = json!({});
        prepare(&manifest, &mut baseline);
        let raw = json!({"enabled":true,"mode":"auto"});
        assert!(collect(&manifest, raw.clone(), &baseline, |_| None).is_ok());
        let error = collect(&manifest, raw, &baseline, |k| {
            (k == "mode").then(|| "manual".into())
        })
        .unwrap_err();
        assert!(error.to_string().contains("访问密钥"));
        let saved = collect(
            &manifest,
            json!({"key":"old","mode":"manual"}),
            &baseline,
            |_| None,
        )
        .unwrap();
        assert_eq!(saved["key"], "old");
        assert_eq!(saved["enabled"], "false");
        assert_eq!(
            options(&manifest["configFields"][1]).nth(1),
            Some(("manual", "手动", Some("指定来源")))
        );
    }

    #[test]
    fn malformed_or_missing_conditions_cannot_be_inverted_to_true() {
        for condition in [
            json!({"and":{"conditions":[]}}),
            json!({"or":{"conditions":false}}),
            json!({"match":{"key":"missing","value":""}}),
            json!({"unknown":{}}),
        ] {
            let field = json!({"dependency":{"not":{"condition":condition}}});
            assert!(!visible(&field, |_| None));
        }
    }

    #[test]
    fn markdown_is_excluded_and_multiline_data_and_extra_keys_round_trip() {
        let manifest = json!({"configFields":[
            {"key":"help","type":"markdown","required":true,"defaultValue":"**帮助**"},
            {"key":"notes","type":"textarea"},
            {"key":"limit","type":"number"},
            {"key":"mode","type":"dropdown","options":[{"value":"1","label":"一"}]}
        ]});
        let mut base = json!({"help":"old","extra":42});
        prepare(&manifest, &mut base);
        assert!(base.get("help").is_none());
        let mut raw = base.clone();
        raw["help"] = json!("injected");
        raw["mode"] = json!("1");
        let saved = collect(&manifest, raw.clone(), &base, |k| {
            (k == "notes").then(|| "A\nB".into())
        })
        .unwrap();
        assert!(saved.get("help").is_none());
        assert_eq!(saved["extra"], 42);
        assert_eq!(saved["notes"], "A\nB");
        assert_eq!(saved["mode"], "1");
        assert!(
            collect(&manifest, raw.clone(), &base, |k| (k == "limit")
                .then(|| "NaN".into()))
            .is_err()
        );
        raw["mode"] = json!("一");
        assert!(collect(&manifest, raw, &base, |_| None).is_err());
    }

    #[test]
    fn only_absolute_plugin_update_addresses_are_suggested() {
        for url in [
            "https://example.org/catalog.json",
            "http://localhost:8000/a?b=c",
        ] {
            assert_eq!(update_url(&json!({"updateUrl":url})), Some(url));
        }
        for url in [
            "catalog.json",
            "//example.org",
            "https:abc",
            "file:///a",
            "https://u:p@example.org/a",
            "https://example.org/#x",
        ] {
            assert!(update_url(&json!({"updateUrl":url})).is_none());
        }
    }
}
