use super::*;
use aes::cipher::{BlockDecrypt, BlockEncrypt, BlockEncryptMut, KeyInit, KeyIvInit};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use md5::{Digest, Md5};
use rquickjs::{Context as JsContext, Function, Runtime};
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};
pub fn execute(request: Request) -> Result<Value> {
    execute_with_limit(request, Duration::from_secs(30))
}
fn execute_with_limit(request: Request, limit: Duration) -> Result<Value> {
    let runtime = Runtime::new()?;
    runtime.set_memory_limit(96 * 1024 * 1024);
    runtime.set_max_stack_size(1024 * 1024);
    let end = Instant::now() + limit;
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > end)));
    let context = JsContext::full(&runtime)?;
    context.with(|ctx| -> Result<()> {
        ctx.globals().set("__host", Function::new(ctx.clone(), |input: String| -> String {
            let result = (|| {
                let v: Value = serde_json::from_str(&input)?;
                dispatch(v["op"].as_str().unwrap_or_default(), v["args"].as_array().context("args")?)
            })();
            match result {
                Ok(value) => json!({"value":value}).to_string(),
                Err(_) => json!({"error":"Host operation failed"}).to_string(),
            }
        })?)?;
        let defaults = json!({
            "__strings":request.plugin.manifest["strings"],
            "__info":{
                "name":request.plugin.name, "version":request.plugin.version,
                "rawScript":request.plugin.script, "author":request.plugin.manifest["author"],
                "description":request.plugin.manifest["description"], "homepage":request.plugin.manifest["homepage"]
            },
            "__kind":request.plugin.kind, "__method":request.method, "__arg":request.argument
        });
        ctx.eval::<(), _>(format!("Object.assign(globalThis,{}); var __result=null;", defaults))?;
        ctx.eval::<(), _>(include_str!("host.js"))?;
        if request.method == "syntax" {
            ctx.eval::<Function, _>(format!("new Function({})", json!(request.plugin.script)))?;
            ctx.globals().set("__result", r#"{"value":{"ok":true}}"#)?;
            return Ok(());
        }
        if ctx.eval::<(), _>(request.plugin.script.as_str()).is_err() {
            bail!("Plugin initialization failed");
        }
        ctx.eval::<(), _>("__run();")?;
        Ok(())
    })?;
    for _ in 0..10000 {
        if context
            .with(|c| c.globals().get::<_, Option<String>>("__result"))?
            .is_some()
        {
            break;
        }
        if !runtime
            .execute_pending_job()
            .map_err(|_| anyhow::anyhow!("Plugin job failed"))?
        {
            bail!("插件没有完成请求")
        }
    }
    let text = context.with(|c| c.globals().get::<_, String>("__result"))?;
    let result: Value = serde_json::from_str(&text)?;
    if result.get("error").is_some() {
        bail!(
            "Plugin call failed: {}",
            result["error"]
                .as_str()
                .unwrap_or("unknown")
                .split("http")
                .next()
                .unwrap_or("error")
        )
    }
    Ok(result["value"].clone())
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn bytes(v: &Value) -> Vec<u8> {
    v.as_array()
        .map(|a| a.iter().map(|n| n.as_u64().unwrap_or(0) as u8).collect())
        .unwrap_or_default()
}
fn encode(bytes: &[u8], encoding: &str) -> String {
    match encoding {
        "base64" => STANDARD.encode(bytes),
        "base64url" => URL_SAFE_NO_PAD.encode(bytes),
        "hex" => hex::encode(bytes),
        "binary" | "latin1" => bytes.iter().map(|b| *b as char).collect(),
        _ => String::from_utf8_lossy(bytes).into(),
    }
}
fn decode(t: &str, encoding: &str) -> Result<Vec<u8>> {
    Ok(match encoding {
        "base64" => STANDARD
            .decode(t.trim())
            .or_else(|_| URL_SAFE_NO_PAD.decode(t.trim_end_matches('=')))?,
        "base64url" => URL_SAFE_NO_PAD.decode(t.trim_end_matches('='))?,
        "hex" => hex::decode(t)?,
        "binary" | "latin1" => t.chars().map(|c| c as u8).collect(),
        _ => t.as_bytes().to_vec(),
    })
}
fn dispatch(op: &str, a: &[Value]) -> Result<Value> {
    let n = Value::Null;
    let at = |i| a.get(i).unwrap_or(&n);
    Ok(match op {
        "encode" => json!(text(at(0)).as_bytes()),
        "decode" => json!(String::from_utf8_lossy(&bytes(at(0))).to_string()),
        "buffer" => json!(decode(text(at(0)), text(at(1)))?),
        "bufferString" => json!(encode(&bytes(at(0)), text(at(1)))),
        "md5" => json!(hex::encode(Md5::digest(if at(0).is_array() {
            bytes(at(0))
        } else {
            text(at(0)).as_bytes().to_vec()
        }))),
        "random" => {
            use rand::RngCore;
            let size = at(0).as_u64().unwrap_or(0).min(4096) as usize;
            let mut b = vec![0; size];
            rand::thread_rng().fill_bytes(&mut b);
            json!(b)
        }
        "aes" => {
            let key = text(at(1)).as_bytes();
            let encrypt = text(at(2)) == "encrypt";
            let input = if encrypt {
                text(at(0)).as_bytes().to_vec()
            } else {
                decode(text(at(0)), text(at(3)))?
            };
            let out = aes_ecb(&input, key, encrypt)?;
            json!(if encrypt {
                encode(&out, text(at(3)))
            } else {
                String::from_utf8(out)?
            })
        }
        "lxAES" => {
            let input = bytes(at(0));
            let mode = text(at(1));
            let key = bytes(at(2));
            let iv = bytes(at(3));
            let out = if mode.ends_with("ecb") {
                aes_ecb(&input, &key, true)?
            } else if mode == "aes-128-cbc" {
                use aes::cipher::block_padding::Pkcs7;
                let mut buffer = vec![0; input.len() + 16];
                buffer[..input.len()].copy_from_slice(&input);
                cbc::Encryptor::<aes::Aes128>::new_from_slices(&key, &iv)
                    .map_err(|_| anyhow::anyhow!("AES key"))?
                    .encrypt_padded_mut::<Pkcs7>(&mut buffer, input.len())
                    .map_err(|_| anyhow::anyhow!("AES padding"))?
                    .to_vec()
            } else {
                bail!("Unsupported AES mode")
            };
            json!(out)
        }
        "rsa" => {
            use rsa::{pkcs1::DecodeRsaPublicKey, pkcs8::DecodePublicKey, traits::PublicKeyParts};
            let key = rsa::RsaPublicKey::from_public_key_pem(text(at(1)))
                .or_else(|_| rsa::RsaPublicKey::from_pkcs1_pem(text(at(1))))?;
            let input = rsa::BigUint::from_bytes_be(&bytes(at(0)));
            if &input >= key.n() {
                bail!("RSA length")
            };
            let out = input.modpow(key.e(), key.n()).to_bytes_be();
            let mut padded = vec![0; key.size()];
            let offset = padded.len() - out.len();
            padded[offset..].copy_from_slice(&out);
            json!(padded)
        }
        "inflate" | "zlib" => {
            let data = bytes(at(if op == "inflate" { 0 } else { 1 }));
            if op == "zlib" && text(at(0)) == "deflate" {
                let mut z =
                    flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                z.write_all(&data)?;
                json!(z.finish()?)
            } else {
                let mut out = Vec::new();
                flate2::read::ZlibDecoder::new(&data[..])
                    .take(8 * 1024 * 1024 + 1)
                    .read_to_end(&mut out)?;
                if out.len() > 8 * 1024 * 1024 {
                    bail!("Inflated data too large")
                };
                if op == "inflate" {
                    json!(String::from_utf8(out)?)
                } else {
                    json!(out)
                }
            }
        }
        "url" => {
            let url = if let Some(base) = at(1).as_str() {
                reqwest::Url::parse(base)?.join(text(at(0)))?
            } else {
                reqwest::Url::parse(text(at(0)))?
            };
            json!({"href":url.as_str(),"origin":url.origin().ascii_serialization(),"protocol":format!("{}:",url.scheme()),"host":url.host_str(),"hostname":url.host_str(),"pathname":url.path(),"search":url.query().map(|q|format!("?{q}")).unwrap_or_default(),"hash":url.fragment().map(|q|format!("#{q}")).unwrap_or_default()})
        }
        "http" => http(a)?,
        "xml" => xml(text(at(0)), text(at(1)), at(2))?,
        _ => bail!("Unknown host operation"),
    })
}
fn aes_ecb(input: &[u8], key: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    let cipher = aes::Aes128::new_from_slice(key).map_err(|_| anyhow::anyhow!("AES key"))?;
    let mut out = input.to_vec();
    if encrypt {
        let padding = 16 - out.len() % 16;
        out.extend(std::iter::repeat_n(padding as u8, padding));
    } else if out.is_empty() || !out.len().is_multiple_of(16) {
        bail!("AES block length")
    }
    for block in out.as_chunks_mut::<16>().0 {
        let b = aes::cipher::generic_array::GenericArray::from_mut_slice(block);
        if encrypt {
            cipher.encrypt_block(b)
        } else {
            cipher.decrypt_block(b)
        }
    }
    if !encrypt {
        let count = *out.last().context("padding")? as usize;
        if count == 0
            || count > 16
            || out[out.len() - count..]
                .iter()
                .any(|b| *b as usize != count)
        {
            bail!("AES padding")
        };
        out.truncate(out.len() - count)
    }
    Ok(out)
}
fn http(a: &[Value]) -> Result<Value> {
    let url = reqwest::Url::parse(text(&a[1]))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("URL scheme")
    }
    let options = &a[3];
    let timeout = options["readTimeoutMs"]
        .as_u64()
        .or_else(|| options["timeout"].as_u64())
        .unwrap_or(12000)
        .clamp(500, 20000);
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(timeout))
        .connect_timeout(Duration::from_secs(8))
        .redirect(if options["followRedirects"] == false {
            reqwest::redirect::Policy::none()
        } else {
            reqwest::redirect::Policy::limited(5)
        })
        .build()?;
    let mut request = client
        .request(reqwest::Method::from_bytes(text(&a[0]).as_bytes())?, url)
        .header("User-Agent", "MusicDesk/0.1");
    if let Some(headers) = options["headers"].as_object() {
        for (k, v) in headers {
            request = request.header(
                k,
                if let Some(s) = v.as_str() {
                    s.to_string()
                } else {
                    v.to_string()
                },
            )
        }
    }
    if a[0] != "GET" {
        let body = if let Some(b) = options["bodyBase64"].as_str() {
            STANDARD.decode(b)?
        } else if options["bodyBytes"].is_array() {
            bytes(&options["bodyBytes"])
        } else if a[2].is_array() {
            bytes(&a[2])
        } else {
            text(&a[2]).as_bytes().to_vec()
        };
        request = request.body(body);
        if let Some(content) = options["contentType"].as_str() {
            request = request.header("Content-Type", content)
        }
    }
    let response = request.send()?;
    let status = response.status().as_u16();
    let headers: serde_json::Map<String, Value> = response
        .headers()
        .iter()
        .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.to_string(), json!(v))))
        .collect();
    let mut body = Vec::new();
    response.take(8 * 1024 * 1024 + 1).read_to_end(&mut body)?;
    if body.len() > 8 * 1024 * 1024 {
        bail!("HTTP response too large")
    }
    Ok(
        json!({"statusCode":status,"status":status,"code":status,"message":"","headers":headers,"body":String::from_utf8_lossy(&body),"bodyBase64":STANDARD.encode(&body)}),
    )
}
fn xml(op: &str, input: &str, q: &Value) -> Result<Value> {
    let doc = roxmltree::Document::parse(input)?;
    let attrs = |n: roxmltree::Node<'_, '_>| -> Value {
        Value::Object(
            n.attributes()
                .map(|a| (a.name().to_string(), json!(a.value())))
                .collect(),
        )
    };
    fn object(n: roxmltree::Node<'_, '_>, source: &str) -> Value {
        json!({"tag":n.tag_name().name(),"attrs":n.attributes().map(|a|(a.name(),a.value())).collect::<std::collections::BTreeMap<_,_>>(),"text":n.descendants().filter(|c|c.is_text()).filter_map(|c|c.text()).collect::<String>(),"innerXml":n.children().map(|c|&source[c.range()]).collect::<String>(),"children":n.children().filter(|c|c.is_element()).map(|c|object(c,source)).collect::<Vec<_>>()})
    }
    if op == "attrs" {
        return Ok(attrs(doc.root_element()));
    }
    fn attribute<'a, 'input>(n: roxmltree::Node<'a, 'input>, key: &str) -> Option<&'a str> {
        if let Some((prefix, name)) = key.split_once(':') {
            n.lookup_namespace_uri(Some(prefix))
                .and_then(|ns| n.attribute((ns, name)))
        } else {
            n.attribute(key)
        }
    }
    let matches = |n: &roxmltree::Node<'_, '_>| {
        n.is_element()
            && q["tag"].as_str().is_none_or(|tag| {
                tag.is_empty() || n.tag_name().name() == tag.rsplit(':').next().unwrap_or(tag)
            })
            && q["attrs"]
                .as_object()
                .is_none_or(|a| a.iter().all(|(k, v)| attribute(*n, k) == v.as_str()))
    };
    if op == "find" {
        return Ok(json!(
            doc.descendants()
                .filter(matches)
                .map(|n| object(n, input))
                .collect::<Vec<_>>()
        ));
    }
    let mut patches = Vec::new();
    if op == "remove" {
        for n in doc.descendants().filter(matches) {
            if !n.ancestors().skip(1).any(|p| matches(&p)) {
                patches.push((n.range(), String::new()))
            }
        }
    } else {
        let tag = q["targetTag"].as_str().unwrap_or_default();
        let attr = q["keyAttr"].as_str().unwrap_or_default();
        for n in doc.descendants().filter(|n| {
            n.is_element() && n.tag_name().name() == tag.rsplit(':').next().unwrap_or(tag)
        }) {
            let Some(key) = attribute(n, attr) else {
                continue;
            };
            let replacement = &q["replacements"][key];
            if !replacement.is_object() {
                continue;
            }
            let value = replacement["value"].as_str().unwrap_or_default();
            let content = if replacement["mode"] == "xml" {
                value.to_string()
            } else {
                value
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
            };
            let range = n.range();
            if let (Some(open), Some(close)) = (
                input[range.clone()].find('>'),
                input[range.clone()].rfind("</"),
            ) {
                patches.push((range.start + open + 1..range.start + close, content));
            }
        }
        if let Some(attrs) = q["rootAttributes"].as_object() {
            let range = doc.root_element().range();
            let start = range.start;
            let finish = start + input[range.clone()].find('>').context("root element")?;
            let opening = &input[start..finish];
            let mut additions = String::new();
            for (key, value) in attrs {
                if key.is_empty()
                    || !key.chars().enumerate().all(|(i, c)| {
                        c == '_'
                            || c.is_ascii_alphabetic()
                            || (i > 0 && (c.is_ascii_digit() || ".:-".contains(c)))
                    })
                {
                    bail!("invalid XML attribute");
                }
                let escaped = value
                    .as_str()
                    .unwrap_or_default()
                    .replace('&', "&amp;")
                    .replace('"', "&quot;")
                    .replace('<', "&lt;");
                let mut position = 1;
                let bytes = opening.as_bytes();
                let mut existing = None;
                // The XML parser validated the opening tag; scan its quoted attributes,
                // including namespace declarations omitted from roxmltree attributes().
                while position < bytes.len() && !bytes[position].is_ascii_whitespace() {
                    position += 1;
                }
                while position < bytes.len() {
                    while position < bytes.len() && bytes[position].is_ascii_whitespace() {
                        position += 1;
                    }
                    let begin = position;
                    while position < bytes.len()
                        && !bytes[position].is_ascii_whitespace()
                        && bytes[position] != b'='
                    {
                        position += 1;
                    }
                    let name = &opening[begin..position];
                    while position < bytes.len()
                        && (bytes[position].is_ascii_whitespace() || bytes[position] == b'=')
                    {
                        position += 1;
                    }
                    if position >= bytes.len() {
                        break;
                    }
                    let quote = bytes[position];
                    position += 1;
                    while position < bytes.len() && bytes[position] != quote {
                        position += 1;
                    }
                    position = (position + 1).min(bytes.len());
                    if name == key {
                        existing = Some(begin..position);
                        break;
                    }
                }
                if let Some(existing) = existing {
                    patches.push((
                        start + existing.start..start + existing.end,
                        format!("{key}=\"{escaped}\""),
                    ));
                } else {
                    additions.push_str(&format!(" {key}=\"{escaped}\""));
                }
            }
            patches.push((finish..finish, additions));
        }
    }
    let mut output = input.to_string();
    patches.sort_by_key(|p| std::cmp::Reverse(p.0.start));
    for (range, new) in patches {
        output.replace_range(range, &new)
    }
    Ok(json!(output))
}
#[cfg(test)]
pub(super) mod tests {
    use super::{aes_ecb, dispatch, execute, execute_with_limit};
    use crate::plugins::{Kind, Plugin, Request};
    use serde_json::json;
    pub fn fixture(script: &str, kind: Kind) -> Plugin {
        Plugin {
            package_id: String::new(),
            package_name: String::new(),
            id: "test".into(),
            name: "Test".into(),
            version: "1".into(),
            kind,
            enabled: true,
            capabilities: vec![],
            disabled_capabilities: vec![],
            sources: json!({}),
            config: json!({}),
            manifest: json!({"strings":{}}),
            script: script.into(),
            subscription: None,
            auto_update: false,
            interval_hours: 24,
            checked_at: 0,
            updated_at: 0,
            last_error: None,
        }
    }
    #[test]
    fn timeout_and_bad_plugin_do_not_poison_next_call() {
        let request = |script: &str| Request {
            plugin: fixture(script, Kind::Lyrico),
            method: "searchSongs".into(),
            argument: json!({}),
        };
        let start = std::time::Instant::now();
        assert!(
            execute_with_limit(
                request("while(true){}"),
                std::time::Duration::from_millis(40)
            )
            .is_err()
        );
        assert!(start.elapsed() < std::time::Duration::from_secs(3));
        assert!(execute(request("throw Error('broken')")).is_err());
        assert_eq!(
            execute(request("function searchSongs(){return [1]}")).unwrap(),
            json!([1])
        );
    }
    #[test]
    fn aes_roundtrip() {
        let encrypted = aes_ecb(b"test", b"0123456789abcdef", true).unwrap();
        assert_eq!(
            aes_ecb(&encrypted, b"0123456789abcdef", false).unwrap(),
            b"test"
        )
    }
    #[test]
    fn lx_promise_and_callbacks() {
        let p = fixture(
            "lx.on(lx.EVENT_NAMES.request, async req => req.info.type);lx.send(lx.EVENT_NAMES.inited,{status:true,sources:{wy:{actions:['musicUrl'],qualitys:['flac']}}});",
            Kind::Lx,
        );
        assert_eq!(
            execute(Request {
                plugin: p,
                method: "musicUrl".into(),
                argument: json!({"source":"wy","info":{"type":"flac"}})
            })
            .unwrap(),
            "flac"
        )
    }
    #[test]
    fn lyrico_sync_host_and_promises() {
        let p = fixture(
            "function searchSongs(r){return [{id:Platform.crypto.md5(r.keyword),title:r.keyword}]}",
            Kind::Lyrico,
        );
        let r = execute(Request {
            plugin: p,
            method: "searchSongs".into(),
            argument: json!({"keyword":"hello"}),
        })
        .unwrap();
        assert_eq!(r[0]["id"], "5d41402abc4b2a76b9719d911017c592")
    }
    #[test]
    fn no_file_process_or_environment_access() {
        let p = fixture(
            "function searchSongs(){return [typeof require,typeof process,typeof std,typeof os]}",
            Kind::Lyrico,
        );
        assert_eq!(
            execute(Request {
                plugin: p,
                method: "searchSongs".into(),
                argument: json!({})
            })
            .unwrap(),
            json!(["undefined", "undefined", "undefined", "undefined"])
        )
    }
    #[test]
    fn xml_namespaced_identity_and_root_replacement() {
        let input = r#"<tt xmlns:ttm="urn:ttm" lang="en"><span ttm:role="bg">old</span></tt>"#;
        let result = dispatch("xml", &[json!("replace"), json!(input), json!({
            "targetTag":"span", "keyAttr":"ttm:role", "replacements":{"bg":{"value":"a&b", "mode":"text"}},
            "rootAttributes":{"lang":"zh", "new":"value"}
        })]).unwrap();
        let result = result.as_str().unwrap();
        assert!(result.contains("a&amp;b"));
        let doc = roxmltree::Document::parse(result).unwrap();
        assert_eq!(doc.root_element().attribute("lang"), Some("zh"));
        assert_eq!(doc.root_element().attribute("new"), Some("value"));
    }
    #[test]
    fn xml_query() {
        let r = dispatch(
            "xml",
            &[
                json!("find"),
                json!("<tt><span role='bg'>word</span></tt>"),
                json!({"tag":"span","attrs":{"role":"bg"}}),
            ],
        )
        .unwrap();
        assert_eq!(r[0]["text"], "word")
    }
}

#[cfg(test)]
mod reference_tests {
    use super::execute;
    use crate::plugins::{Kind, Request, engine::tests::fixture};
    use serde_json::json;
    #[test]
    #[ignore = "reads locally downloaded public reference scripts"]
    fn lx_reference_initialization() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/references/lx-sources");
        let mut initialized = 0;
        for name in ["sixyin", "lx", "flower", "huibq", "juhe"] {
            let script = std::fs::read_to_string(root.join(format!("{name}.js"))).unwrap();
            let result = execute(Request {
                plugin: {
                    let mut p = fixture(&script, Kind::Lx);
                    for (field, header) in [
                        ("name", "@name"),
                        ("author", "@author"),
                        ("versionName", "@version"),
                        ("description", "@description"),
                        ("homepage", "@homepage"),
                    ] {
                        if let Some(value) = script.lines().take(30).find_map(|l| {
                            l.trim()
                                .trim_start_matches('*')
                                .trim()
                                .strip_prefix(header)
                                .map(str::trim)
                        }) {
                            p.manifest[field] = json!(value);
                            if field == "name" {
                                p.name = value.into()
                            }
                            if field == "versionName" {
                                p.version = value.into()
                            }
                        }
                    }
                    p
                },
                method: "inspect".into(),
                argument: json!({}),
            });
            match result {
                Ok(v) => {
                    assert!(v["sources"].is_object());
                    initialized += 1;
                    println!("{name}: initialized")
                }
                Err(e) => {
                    println!("{name}: {e}");
                    let script = std::fs::read_to_string(root.join(format!("{name}.js"))).unwrap();
                    execute(Request {
                        plugin: fixture(&script, Kind::Lx),
                        method: "syntax".into(),
                        argument: json!({}),
                    })
                    .expect("reference syntax validation");
                }
            }
        }
        assert!(
            initialized >= 3,
            "Expected at least three available public reference sources"
        )
    }
}
