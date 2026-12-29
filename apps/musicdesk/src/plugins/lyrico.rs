//! Lyrico Host API 5. All module names are relative to one in-memory package.
//! No filesystem, network, native-module or Node resolver is registered.
use super::{Kind, Plugin, install::safe_relative};
use anyhow::{Context, Result, ensure};
use rquickjs::{
    Ctx, Function, Module, Runtime,
    loader::{BuiltinLoader, Resolver},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const API: u64 = 5;
pub(super) const HOST_API: u64 = 5;
const MODULE_LIMIT: usize = 1024 * 1024;
const BUNDLE_LIMIT: usize = 5 * 1024 * 1024;
const CALLBACKS: [&str; 3] = ["searchSongs", "getLyrics", "searchCovers"];
type Modules = BTreeMap<String, String>;

pub(crate) fn is_module(plugin: &Plugin) -> bool {
    plugin.kind == Kind::Lyrico && plugin.manifest["scriptType"] == "module"
}

fn version(manifest: &Value, key: &str, max: u64) -> Result<u64> {
    let Some(value) = manifest.get(key) else {
        return Ok(1);
    };
    value
        .as_u64()
        .filter(|v| (1..=max).contains(v))
        .with_context(|| format!("不支持的 Lyrico {key}，当前支持 1–{max}"))
}

pub(super) fn validate_manifest(manifest: &Value) -> Result<()> {
    ensure!(manifest.is_object(), "Lyrico 清单必须是对象");
    if let Some(code) = manifest.get("versionCode") {
        ensure!(
            code.as_u64().is_some_and(|v| v > 0),
            "Lyrico versionCode 必须是正整数"
        );
    }
    if let Some(url) = manifest.get("updateUrl").filter(|v| !v.is_null()) {
        absolute_url(url.as_str().context("Lyrico updateUrl 格式错误")?)?;
    }
    version(manifest, "apiVersion", API)?;
    let host = version(manifest, "minHostApiVersion", HOST_API)?;
    if let Some(kind) = manifest.get("scriptType") {
        ensure!(
            kind == "module" || kind == "script",
            "不支持的 Lyrico scriptType"
        );
        if kind == "module" {
            ensure!(host >= 5, "Lyrico 模块须声明 minHostApiVersion 5");
            ensure!(
                manifest
                    .get("includeDirs")
                    .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty)),
                "Lyrico 模块不能使用 includeDirs"
            );
        }
    }
    if let Some(capabilities) = manifest.get("capabilities") {
        let declared = capabilities
            .as_array()
            .context("Lyrico capabilities 必须是数组")?;
        ensure!(
            declared
                .iter()
                .all(|c| c.as_str().is_some_and(|name| CALLBACKS.contains(&name))),
            "Lyrico 声明了不支持的能力"
        );
    }
    Ok(())
}

fn absolute_url(raw: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(raw).context("Lyrico 更新目录地址无效")?;
    super::install::validate_download_url(&url)?;
    ensure!(url.fragment().is_none(), "Lyrico 更新地址不能包含片段");
    Ok(url)
}

/// A Lyrico versionName is for display. versionCode governs updates when
/// both manifests declare it, including non-semver names and unchanged names.
pub(crate) fn code_order(incoming: &Plugin, installed: &Plugin) -> Option<std::cmp::Ordering> {
    if incoming.kind != Kind::Lyrico || installed.kind != Kind::Lyrico {
        return None;
    }
    let current = installed.manifest["versionCode"].as_u64()?;
    // A feed must not bypass the monotonic version check by dropping versionCode.
    Some(
        incoming.manifest["versionCode"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&current),
    )
}

pub(crate) struct CatalogEntry<'a> {
    pub(crate) url: reqwest::Url,
    item: &'a Value,
    versioned: bool,
}

pub(crate) fn catalog<'a>(
    doc: &'a Value,
    origin: &reqwest::Url,
    selected: &[String],
) -> Result<Vec<CatalogEntry<'a>>> {
    let versioned = doc.get("schemaVersion").is_some();
    ensure!(
        !versioned || doc["schemaVersion"].as_u64() == Some(1),
        "不支持的 Lyrico 目录版本"
    );
    let entries = doc["plugins"]
        .as_array()
        .context("Lyrico 订阅目录必须包含 plugins 数组")?;
    ensure!(
        (1..=32).contains(&entries.len()),
        "Lyrico 订阅目录应包含 1–32 项"
    );
    let mut ids = BTreeSet::new();
    entries
        .iter()
        .filter(|item| selected.is_empty() || selected.iter().any(|id| item["id"] == *id))
        .map(|item| {
            let id = item["id"].as_str().context("Lyrico 订阅缺少插件 ID")?;
            ensure!(
                !id.is_empty() && ids.insert(id),
                "Lyrico 订阅的插件 ID 为空或重复"
            );
            if versioned {
                ensure!(
                    ["name", "versionName", "downloadUrl"]
                        .iter()
                        .all(|key| item[key].as_str().is_some_and(|v| !v.trim().is_empty()))
                        && ["versionCode", "apiVersion", "size"]
                            .iter()
                            .all(|key| item[key].as_u64().is_some_and(|v| v > 0))
                        && item["sha256"]
                            .as_str()
                            .is_some_and(|hash| hash.len() == 64
                                && hash.bytes().all(|c| c.is_ascii_hexdigit())),
                    "Lyrico 目录的版本、下载地址、大小或校验信息无效"
                );
            }
            version(item, "apiVersion", API)?;
            version(item, "minHostApiVersion", HOST_API)?;
            let link = if let Some(link) = item["downloadUrl"].as_str() {
                link
            } else {
                let asset = item["asset"].as_str().context("Lyrico 订阅缺少下载地址")?;
                safe_relative(asset)?;
                asset
            };
            let url = absolute_url(origin.join(link)?.as_str())?;
            Ok(CatalogEntry {
                url,
                item,
                versioned,
            })
        })
        .collect()
}

impl CatalogEntry<'_> {
    pub(crate) fn verify_bytes(&self, bytes: &[u8]) -> Result<()> {
        use sha2::{Digest, Sha256};
        ensure!(bytes.starts_with(b"PK"), "Lyrico 订阅条目必须是单插件 ZIP");
        if let Some(size) = self.item.get("size") {
            ensure!(
                size.as_u64() == Some(bytes.len() as u64),
                "Lyrico 下载大小不符"
            );
        }
        if let Some(hash) = self.item.get("sha256") {
            ensure!(
                hash.as_str().is_some_and(
                    |hash| hex::encode(Sha256::digest(bytes)).eq_ignore_ascii_case(hash)
                ),
                "Lyrico 下载校验失败"
            );
        }
        Ok(())
    }

    pub(crate) fn verify_plugins(&self, plugins: &[Plugin]) -> Result<()> {
        let [plugin] = plugins else {
            anyhow::bail!("Lyrico 订阅每个 ZIP 必须恰好包含一个插件")
        };
        ensure!(
            plugin.kind == Kind::Lyrico && self.item["id"] == plugin.id,
            "Lyrico 目录与插件身份不一致"
        );
        for key in ["versionName", "versionCode", "apiVersion"] {
            ensure!(
                (!self.versioned && self.item.get(key).is_none())
                    || self.item[key] == plugin.manifest[key],
                "Lyrico 目录与插件 {key} 不一致"
            );
        }
        if self.versioned || self.item.get("minHostApiVersion").is_some() {
            ensure!(
                version(self.item, "minHostApiVersion", HOST_API)?
                    == version(&plugin.manifest, "minHostApiVersion", HOST_API)?,
                "Lyrico 目录与插件所需宿主版本不一致"
            );
        }
        Ok(())
    }
}

pub(super) fn entry(manifest: &Value) -> Result<&str> {
    let name = match manifest.get("entry") {
        Some(v) => v.as_str().context("Lyrico 入口应为字符串")?,
        None => "source.js",
    };
    safe_relative(name)?;
    Ok(name)
}

/// MusicDesk uses simplified Chinese. Resolve display text only; identifiers,
/// credentials, option values and ordinary defaults must remain byte-for-byte.
pub(super) fn localize(
    manifest: &mut Value,
    files: &BTreeMap<String, Vec<u8>>,
    prefix: &str,
) -> Result<()> {
    let i18n = &manifest["i18n"];
    let resources = &i18n["resources"];
    let default = i18n["defaultLocale"].as_str().unwrap_or("en");
    let mut strings = manifest["strings"].as_object().cloned().unwrap_or_default();
    let mut locale = None;
    for lang in [default, "zh", "zh-Hans", "zh-CN"] {
        let Some(path) = resources[lang].as_str() else {
            continue;
        };
        safe_relative(path)?;
        ensure!(owns(files, prefix, path), "Lyrico 语言文件不能引用其他插件");
        let Some(data) = files.get(&format!("{prefix}{path}")) else {
            continue;
        };
        ensure!(data.len() <= 512 * 1024, "Lyrico 语言文件过大");
        let map: BTreeMap<String, String> =
            serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data))
                .context("Lyrico 语言文件格式错误")?;
        strings.extend(map.into_iter().map(|(k, v)| (k, Value::String(v))));
        locale = Some(lang.to_owned());
    }
    // Exported module bundles contain the resolved labels and runtime strings.
    // Do not interpret an escaped literal @ a second time on re-import.
    if locale.is_none() && manifest["strings"].is_object() {
        return Ok(());
    }
    let resolve = |obj: &mut Value, key: &str| {
        let Some(key_ref) = obj[key].as_str().and_then(|s| s.strip_prefix('@')) else {
            return;
        };
        if key_ref.starts_with('@') {
            obj[key] = json!(key_ref);
        } else if let Some(value) = strings.get(key_ref).filter(|v| v.is_string()) {
            obj[key] = value.clone();
        }
    };
    resolve(manifest, "name");
    resolve(manifest, "description");
    if let Some(fields) = manifest
        .get_mut("configFields")
        .and_then(Value::as_array_mut)
    {
        for field in fields {
            for key in ["title", "summary", "group"] {
                resolve(field, key)
            }
            if field["type"] == "markdown" {
                resolve(field, "defaultValue")
            }
            if let Some(options) = field.get_mut("options").and_then(Value::as_array_mut) {
                for option in options {
                    resolve(option, "label");
                    resolve(option, "summary");
                }
            }
        }
    }
    if let Some(lang) = locale {
        manifest["_musicdesk_locale"] = Value::String(lang);
    }
    manifest["strings"] = Value::Object(strings);
    Ok(())
}

pub(super) fn normalize_config(plugin: &Plugin, argument: &mut Value) {
    let Some(config) = argument.get_mut("config").and_then(Value::as_object_mut) else {
        return;
    };
    if let Some(fields) = plugin.manifest["configFields"].as_array() {
        for field in fields {
            let Some(key) = field["key"].as_str() else {
                continue;
            };
            if field["type"] == "markdown" {
                config.remove(key);
            } else {
                config
                    .entry(key)
                    .or_insert_with(|| field["defaultValue"].clone());
            }
        }
    }
    for value in config.values_mut() {
        if !value.is_string() {
            *value = Value::String(if value.is_null() {
                String::new()
            } else {
                value.to_string()
            });
        }
    }
}

fn is_source(name: &str) -> bool {
    name.ends_with(".js") || name.ends_with(".mjs")
}

fn valid_name(name: &str) -> bool {
    is_source(name)
        && !name.contains(['\\', ':', '?', '#', '\0'])
        && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

// A nested plugin in the same archive has its own root and must not become a
// dependency of its parent (including through dynamic import).
pub(super) fn owns(files: &BTreeMap<String, Vec<u8>>, prefix: &str, relative: &str) -> bool {
    !relative
        .match_indices('/')
        .any(|(i, _)| files.contains_key(&format!("{prefix}{}manifest.json", &relative[..=i])))
}

pub(super) fn pack(
    files: &BTreeMap<String, Vec<u8>>,
    prefix: &str,
    manifest: &Value,
    limit: usize,
) -> Result<String> {
    let entry = entry(manifest)?;
    let mut modules = BTreeMap::new();
    let mut budget = limit.min(BUNDLE_LIMIT);
    for (path, data) in files {
        let Some(name) = path.strip_prefix(prefix) else {
            continue;
        };
        if !is_source(name) || !owns(files, prefix, name) {
            continue;
        }
        ensure!(valid_name(name), "Lyrico 模块路径无效");
        ensure!(data.len() <= MODULE_LIMIT, "Lyrico 单个模块不能超过 1 MiB");
        budget = budget
            .checked_sub(data.len())
            .context("Lyrico 模块包超过大小上限")?;
        let source = std::str::from_utf8(data)
            .context("Lyrico 模块不是 UTF-8")?
            .trim_start_matches('\u{feff}');
        modules.insert(name, source);
    }
    ensure!(
        modules.contains_key(entry),
        "找不到 Lyrico 模块入口（.js / .mjs）"
    );
    // Keep code in the existing script field: size accounting, content hashes,
    // updates, worker transport and script-free UI summaries cover all modules.
    let snapshot = serde_json::to_string(&modules)?;
    ensure!(snapshot.len() <= limit, "Lyrico 模块包超过大小上限");
    Ok(snapshot)
}

pub(crate) fn modules(plugin: &Plugin) -> Result<Modules> {
    let modules: Modules = serde_json::from_str(&plugin.script).context("Lyrico 模块包无效")?;
    ensure!(
        modules.len() <= 512 && modules.contains_key(entry(&plugin.manifest)?),
        "Lyrico 模块入口缺失或文件过多"
    );
    let mut budget = BUNDLE_LIMIT;
    for (name, source) in &modules {
        ensure!(
            valid_name(name) && source.len() <= MODULE_LIMIT,
            "Lyrico 模块路径或大小不合法"
        );
        budget = budget
            .checked_sub(source.len())
            .context("Lyrico 模块包超过大小上限")?;
    }
    Ok(modules)
}

struct PackageResolver(BTreeSet<String>);

impl PackageResolver {
    fn relative(&self, base: &str, specifier: &str) -> Option<String> {
        if !self.0.contains(base) || !(specifier.starts_with("./") || specifier.starts_with("../"))
        {
            return None;
        }
        let mut parts: Vec<_> = base.split('/').collect();
        parts.pop();
        for part in specifier.split('/') {
            match part {
                "" => return None,
                "." => (),
                ".." => {
                    parts.pop()?;
                }
                _ => parts.push(part),
            }
        }
        let name = parts.join("/");
        self.0.contains(&name).then_some(name)
    }
}

impl Resolver for PackageResolver {
    fn resolve<'js>(&mut self, _: &Ctx<'js>, base: &str, name: &str) -> rquickjs::Result<String> {
        self.relative(base, name)
            .ok_or_else(|| rquickjs::Error::new_resolving(base, name))
    }
}

pub(super) struct Entry {
    name: String,
    source: String,
}

impl Entry {
    pub(super) fn load(runtime: &Runtime, plugin: &Plugin) -> Result<Self> {
        validate_manifest(&plugin.manifest)?;
        let entry = entry(&plugin.manifest)?;
        let modules = modules(plugin)?;
        let resolver = PackageResolver(modules.keys().cloned().collect());
        let mut loader = BuiltinLoader::default();
        let mut source = None;
        for (name, code) in modules {
            // rquickjs exposes meta() only after evaluation. Set these properties
            // before user code runs, leaving all import/export syntax to QuickJS.
            let mut url = reqwest::Url::parse("lyrico-plugin:/")?;
            url.path_segments_mut()
                .map_err(|_| anyhow::anyhow!("Lyrico 模块地址无效"))?
                .clear()
                .extend(name.split('/'));
            let code = format!(
                "import.meta.main={};import.meta.url={};\n{code}",
                name == entry,
                json!(url.as_str())
            );
            if name == entry {
                source = Some(code);
            } else {
                loader.add_module(name, code);
            }
        }
        runtime.set_loader(resolver, loader);
        Ok(Self {
            name: entry.to_owned(),
            source: source.context("Lyrico 模块入口不存在")?,
        })
    }

    pub(super) fn evaluate(self, ctx: &Ctx<'_>, plugin: &Plugin, method: &str) -> Result<()> {
        let module = Module::declare(ctx.clone(), self.name, self.source)
            .context("Lyrico 模块编译失败，请检查语法和包内相对导入路径")?;
        if method == "syntax" {
            ctx.globals().set("__result", r#"{"value":{"ok":true}}"#)?;
            return Ok(());
        }
        let (module, ready) = module.eval().context("Lyrico 模块链接失败")?;
        for _ in 0..10_000 {
            if let Some(result) = ready.result::<()>() {
                if let Err(error) = result {
                    // Use the ordinary worker error path so URLs and config values
                    // are redacted before the diagnostic leaves the worker.
                    let caught = rquickjs::CaughtError::from_error(ctx, error);
                    let reason = match caught {
                        rquickjs::CaughtError::Exception(err) => format!(
                            "{} {}",
                            err.message().unwrap_or_default(),
                            err.stack().unwrap_or_default()
                        ),
                        rquickjs::CaughtError::Value(v) => v
                            .as_string()
                            .and_then(|s| s.to_string().ok())
                            .unwrap_or_default(),
                        _ => String::new(),
                    };
                    ctx.globals().set(
                        "__result",
                        json!({"error":format!("Lyrico 模块初始化失败 {reason}")}).to_string(),
                    )?;
                    return Ok(());
                }
                if method == "inspect" {
                    for capability in &plugin.capabilities {
                        ensure!(
                            module.get::<_, Function>(capability.as_str()).is_ok(),
                            "Lyrico 入口缺少具名函数导出 {capability}"
                        );
                    }
                } else {
                    ensure!(
                        CALLBACKS.contains(&method)
                            && plugin.capabilities.iter().any(|c| c == method),
                        "Lyrico 模块未声明此能力"
                    );
                    let callback: Function =
                        module.get(method).context("Lyrico 入口缺少具名函数导出")?;
                    ctx.globals().set("__lyricoCallback", callback)?;
                }
                return Ok(());
            }
            ensure!(
                ctx.execute_pending_job(),
                "Lyrico 模块初始化的 Promise 未完成"
            );
        }
        anyhow::bail!("Lyrico 模块初始化超出任务上限")
    }
}

#[cfg(test)]
mod tests {
    use super::{BTreeMap, Kind, MODULE_LIMIT, Plugin, Result, Value, json, validate_manifest};
    use crate::plugins::{Request, engine, install};

    fn plugin(manifest: Value, sources: &[(&str, &str)]) -> Result<Plugin> {
        let mut files = BTreeMap::from([(
            "test/manifest.json".to_owned(),
            serde_json::to_vec(&manifest)?,
        )]);
        for (name, code) in sources {
            files.insert(format!("test/{name}"), code.as_bytes().to_vec());
        }
        let (manifest, script) =
            install::unpack_lyrico_entries(&files, "test/manifest.json", 16 * MODULE_LIMIT)?;
        install::make(Kind::Lyrico, manifest, script, None)
    }

    fn manifest() -> Value {
        json!({"id":"com.example.module","name":"Test","apiVersion":5,
               "minHostApiVersion":5,"scriptType":"module","entry":"source.mjs"})
    }

    fn run(p: &Plugin, method: &str, argument: Value) -> Result<Value> {
        engine::execute(Request {
            plugin: p.clone(),
            method: method.to_owned(),
            argument,
        })
    }

    #[test]
    fn module_links_relative_imports_cycles_reexports_and_top_level_await() {
        let p = plugin(
            manifest(),
            &[
                (
                    "source.mjs",
                    r#"export { searchSongs } from './lib/entry.js';
                export const root = [import.meta.main, import.meta.url];"#,
                ),
                (
                    "lib/entry.js",
                    r#"import { root } from '../source.mjs';
                import { state } from './中文 1.mjs';
                const ready = await Promise.resolve('ok');
                export async function searchSongs({keyword}) {
                    const same = await import('../lib/./中文 1.mjs');
                    return [keyword, ready, root, same.state === state, state, globalThis.count,
                        Platform.runtime.getInfo(), typeof include];
                }"#,
                ),
                (
                    "lib/中文 1.mjs",
                    r#"globalThis.count = (globalThis.count || 0) + 1;
                export const state = [import.meta.main, import.meta.url];"#,
                ),
            ],
        )
        .unwrap();
        for method in ["syntax", "inspect"] {
            assert_eq!(run(&p, method, json!({})).unwrap()["ok"], true);
        }
        let v = run(&p, "searchSongs", json!({"keyword":"测试"})).unwrap();
        assert_eq!(v[0], "测试");
        assert_eq!(v[1], "ok");
        assert_eq!(v[2], json!([true, "lyrico-plugin:/source.mjs"]));
        assert_eq!(v[3], true);
        assert_eq!(
            v[4],
            json!([false, "lyrico-plugin:/lib/%E4%B8%AD%E6%96%87%201.mjs"])
        );
        assert_eq!(v[5], 1);
        assert_eq!(v[6]["hostApiVersion"], 5);
        assert_eq!(v[6]["supportedScriptTypes"], json!(["script", "module"]));
        assert!(
            v[6]["supportedHostApis"]
                .as_array()
                .unwrap()
                .contains(&json!("http.getBytes"))
        );
        assert_eq!(v[7], "undefined");
        assert!(run(&p, "getLyrics", json!({})).is_err());
    }

    #[test]
    fn module_rejects_external_imports_nested_plugins_and_oversized_sources() {
        for path in [
            "../source.mjs",
            "/source.mjs",
            "file:///source.mjs",
            "https://example.invalid/x.js",
            "node:fs",
            "lib.js",
            "./lib",
            "./missing.js",
            "./nested/lib.js",
            "./data.json",
        ] {
            let code = format!("import '{path}'; export function searchSongs(){{}}");
            let p = plugin(
                manifest(),
                &[
                    ("source.mjs", &code),
                    ("lib.js", ""),
                    ("nested/manifest.json", "{}"),
                    ("nested/lib.js", ""),
                    ("data.json", "{}"),
                ],
            )
            .unwrap();
            assert!(run(&p, "inspect", json!({})).is_err(), "{path}");
        }
        let p = plugin(
            manifest(),
            &[(
                "source.mjs",
                "export const searchSongs=()=>import('../bad.js')",
            )],
        )
        .unwrap();
        assert!(run(&p, "searchSongs", json!({})).is_err());
        assert!(plugin(manifest(), &[("source.mjs", &" ".repeat(MODULE_LIMIT + 1))]).is_err());
    }

    #[test]
    fn module_requires_named_callbacks_and_settled_promises() {
        for code in [
            "export default {searchSongs(){}}; globalThis.searchSongs = () => []",
            "export const searchSongs = true",
            "export function searchSongs(){}; await Promise.reject(new Error('failed'))",
            "export function searchSongs(){}; await new Promise(()=>{})",
        ] {
            let p = plugin(manifest(), &[("source.mjs", code)]).unwrap();
            assert!(run(&p, "syntax", json!({})).is_ok());
            assert!(run(&p, "inspect", json!({})).is_err());
        }
        let p = plugin(
            manifest(),
            &[(
                "source.mjs",
                "export const searchSongs=()=>new Promise(()=>{})",
            )],
        )
        .unwrap();
        assert!(run(&p, "searchSongs", json!({})).is_err());
        let p = plugin(
            manifest(),
            &[(
                "source.mjs",
                "export async function searchSongs(req){throw Error('oops '+req.config.token)}",
            )],
        )
        .unwrap();
        let msg = run(&p, "searchSongs", json!({"config":{"token":"mock-secret"}}))
            .unwrap_err()
            .to_string();
        assert!(msg.contains("oops") && !msg.contains("mock-secret"));
    }

    #[test]
    fn lyrico_http_preserves_duplicate_headers_and_separates_binary_and_text() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut socket = stream.unwrap();
                socket
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .unwrap();
                let mut buf = [0; 2048];
                assert!(socket.read(&mut buf).unwrap() > 0);
                socket.write_all(b"HTTP/1.1 200 OK\r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\nContent-Length: 3\r\nConnection: close\r\n\r\nxyz").unwrap();
            }
        });
        let p=plugin(manifest(),&[("source.mjs",r#"
            export const searchSongs=({url})=>{
                const a=Platform.http.get(url);
                const b=Platform.http.getBytes(url);
                return [a.code,a.message,a.headers['Set-Cookie'],a.body,a.bodyBase64,b.body,b.bodyBase64];
            }"#)]).unwrap();
        let v = run(
            &p,
            "searchSongs",
            json!({"url":format!("http://{address}/")}),
        )
        .unwrap();
        assert_eq!(v, json!([200, "OK", ["a=1", "b=2"], "xyz", "", "", "eHl6"]));
        server.join().unwrap();
    }

    #[test]
    fn lyrico_module_meta_escapes_percent_and_never_exposes_timers_or_require() {
        let p=plugin(manifest(),&[("source.mjs","export const searchSongs=async()=>[(await import('./%23.js')).url,typeof setTimeout,typeof require];"),
            ("%23.js","export const url=import.meta.url;")]).unwrap();
        assert_eq!(
            run(&p, "searchSongs", json!({})).unwrap(),
            json!(["lyrico-plugin:/%2523.js", "undefined", "undefined"])
        );
        let p = plugin(
            manifest(),
            &[
                (
                    "source.mjs",
                    "import './lib.js' with {type:'json'};export function searchSongs(){}",
                ),
                ("lib.js", ""),
            ],
        )
        .unwrap();
        assert!(run(&p, "inspect", json!({})).is_err());
    }

    #[test]
    fn host_and_callback_versions_are_checked_independently() {
        for api in 1..=5 {
            assert!(validate_manifest(&json!({"apiVersion":api,"minHostApiVersion":1})).is_ok());
            let mut m = manifest();
            m["apiVersion"] = json!(api);
            assert!(validate_manifest(&m).is_ok());
        }
        for bad in [
            json!({"apiVersion":6}),
            json!({"minHostApiVersion":6}),
            json!({"apiVersion":0}),
            json!({"scriptType":"module","minHostApiVersion":4}),
            json!({"scriptType":"unknown"}),
            json!({"scriptType":"module","minHostApiVersion":5,"includeDirs":["lib"]}),
            json!({"capabilities":["musicUrl"]}),
        ] {
            assert!(validate_manifest(&bad).is_err());
        }
    }

    #[test]
    fn legacy_script_checks_all_declared_callbacks_before_installing() {
        let mut p = plugin(
            json!({"id":"legacy.arrow","capabilities":["getLyrics"]}),
            &[("source.js", "const getLyrics = async () => null;")],
        )
        .unwrap();
        assert!(run(&p, "inspect", json!({})).is_ok());
        assert!(run(&p, "getLyrics", json!({})).unwrap().is_null());
        p.capabilities.push("searchSongs".into());
        assert!(run(&p, "inspect", json!({})).is_err());
    }

    #[test]
    fn legacy_includes_localized_settings_and_config_strings() {
        let p = plugin(json!({"id":"legacy","apiVersion":5,"minHostApiVersion":4,
            "name":"@name","description":"@@display","capabilities":[], "includeDirs":["lib"],
            "configFields":[{"key":"enabled","type":"switch","title":"@title","defaultValue":false},
                            {"key":"readme","type":"markdown","defaultValue":"@title"}],
            "i18n":{"defaultLocale":"en","resources":{"en":"en.json","zh-CN":"zh.json"}}}),&[
            ("lib/b.js","order.push(2)"),("lib/a.js","const order=[1]"),
            ("en.json",r#"{"title":"Enabled","name":"Source"}"#),
            ("zh.json",r#"{"name":"测试来源","message":"%1$s（%2$d%%）"}"#),
            ("source.js", r#"include('lib/a.js');
                function searchSongs({config}) {
                    return [order, Platform.i18n.getLocale(), Platform.i18n.t('message','完成',10),config]
                }"#),
        ]).unwrap();
        assert_eq!(p.name, "测试来源");
        assert_eq!(p.manifest["description"], "@display");
        assert_eq!(p.manifest["configFields"][0]["title"], "Enabled");
        assert_eq!(p.capabilities, ["searchSongs"]);
        assert_eq!(
            run(
                &p,
                "searchSongs",
                json!({"config":{"readme":"ignored","n":4}})
            )
            .unwrap(),
            json!([[1,2],"zh-CN","完成（10%）",{"enabled":"false","n":"4"}])
        );
    }
}
