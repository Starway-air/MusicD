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
type Cache = std::rc::Rc<std::cell::RefCell<lyrico_cache::State>>;

#[cfg(test)]
pub fn execute(request: Request) -> Result<Value> {
    execute_cached(request, Default::default())
}

pub(super) fn execute_cached(request: Request, cache: Cache) -> Result<Value> {
    let plugin_id = request.plugin.id.clone();
    let action = request.method.clone();
    let _span = crate::profile::span_with_detail("plugin", "invoke", move || {
        format!("plugin={plugin_id};action={action}")
    });
    execute_with_limit(request, Duration::from_secs(30), cache)
}
fn execute_with_limit(mut request: Request, limit: Duration, cache: Cache) -> Result<Value> {
    if request.plugin.kind == Kind::NativeRust {
        let artifact_path = request.plugin.manifest["artifactPath"]
            .as_str()
            .context("原生插件 manifest 缺少 artifactPath")?;
        let path = std::path::Path::new(artifact_path);
        let transport = match request.plugin.manifest["transport"].as_str() {
            Some(value) => serde_json::from_value::<native::NativePluginTransport>(json!(value))?,
            None => native::detect_transport(path)?,
        };
        let config = request
            .argument
            .get("config")
            .cloned()
            .unwrap_or_else(|| json!({}));
        return native::invoke_native(path, transport, &request.method, &request.argument, &config);
    }
    let runtime = Runtime::new()?;
    runtime.set_memory_limit(96 * 1024 * 1024);
    runtime.set_max_stack_size(1024 * 1024);
    let end = Instant::now() + limit;
    let inspect = request.method == "inspect";
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > end)));
    let is_lyrico = request.plugin.kind == Kind::Lyrico;
    if is_lyrico {
        lyrico::normalize_config(&request.plugin, &mut request.argument);
    }
    let module = lyrico::is_module(&request.plugin)
        .then(|| lyrico::Entry::load(&runtime, &request.plugin))
        .transpose()?;
    let context = JsContext::full(&runtime)?;
    context.with(|ctx| -> Result<()> {
        ctx.globals().set("__host", Function::new(ctx.clone(), move |input: String| -> String {
            let result = (|| {
                let v: Value = serde_json::from_str(&input)?;
                let op = v["op"].as_str().unwrap_or_default();
                let args = v["args"].as_array().context("args")?;
                if op == "http" || (is_lyrico && op == "lyricoHttp") {
                    let remaining = end.saturating_duration_since(Instant::now());
                    let maximum = if inspect { Duration::from_secs(5) } else { Duration::from_secs(20) };
                    http(args, remaining.min(maximum), op == "lyricoHttp")
                } else if is_lyrico && op == "lyricoCache" {
                    Ok(cache.borrow_mut().call(args,lyrico_cache::now_ms()))
                } else if is_lyrico && op == "sleep" {
                    let delay = Duration::from_millis(args.first().and_then(Value::as_u64).context("delay")?);
                    if delay > end.saturating_duration_since(Instant::now()) {
                        bail!("Plugin delay exceeds deadline");
                    }
                    std::thread::sleep(delay);
                    Ok(Value::Null)
                } else {
                    dispatch(op, args)
                }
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
                "moduleId":request.plugin.manifest["foliumModuleId"],
                "rawScript":if module.is_some() { "" } else { &request.plugin.script },
                "author":request.plugin.manifest["author"],
                "isModule":module.is_some(), "hostApi":lyrico::HOST_API, "pluginApi":lyrico::API,
                "appVersion":env!("CARGO_PKG_VERSION"),
                "locale":request.plugin.manifest["_musicdesk_locale"],
                "includes":request.plugin.manifest["_musicdesk_includes"],
                "capabilities":request.plugin.capabilities,
                "description":request.plugin.manifest["description"], "homepage":request.plugin.manifest["homepage"]
            },
            "__kind":request.plugin.kind, "__method":request.method, "__arg":request.argument
        });
        ctx.eval::<(), _>(format!("Object.assign(globalThis,{}); var __result=null;", defaults))?;
        let declared_sources = serde_json::to_string(&request.plugin.manifest["sources"])?;
        ctx.eval::<(), _>(format!(
            "globalThis.__foliumDeclaredSources={declared_sources};"
        ))?;
        ctx.eval::<(), _>(include_str!("host.js"))?;
        if let Some(module) = module {
            return module.evaluate(&ctx, &request.plugin, &request.method);
        }
        let script = request.plugin.script.trim_start_matches('\u{feff}');
        let script = if request.plugin.kind == Kind::FoliumSource {
            folium_client_script(script)?
        } else {
            script.to_owned()
        };
        if request.method == "syntax" {
            ctx.eval::<Function, _>(format!("new Function({})", json!(script)))?;
            ctx.globals().set("__result", r#"{"value":{"ok":true}}"#)?;
            return Ok(());
        }
        if ctx.eval::<(), _>(script).is_err() {
            bail!("Plugin initialization failed");
        }
        Ok(())
    })?;
    let mut pumps = 0;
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
            if pumps >= 512 || !context.with(|ctx| ctx.eval::<bool, _>("globalThis.__run()"))? {
                bail!("插件没有完成请求")
            }
            pumps += 1;
        }
    }
    let text = context.with(|c| c.globals().get::<_, String>("__result"))?;
    let result: Value = serde_json::from_str(&text)?;
    if result.get("error").is_some() {
        let mut message = result["error"]
            .as_str()
            .unwrap_or("unknown")
            .split("http")
            .next()
            .unwrap_or("error")
            .to_owned();
        if let Some(config) = request.argument["config"].as_object() {
            for secret in config
                .values()
                .filter_map(Value::as_str)
                .filter(|value| !value.is_empty())
            {
                message = message.replace(secret, "[已隐藏]");
            }
        }
        bail!(
            "Plugin call failed: {}",
            message.chars().take(500).collect::<String>()
        )
    }
    Ok(result["value"].clone())
}
fn folium_client_script(source: &str) -> Result<String> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ScanState {
        Code,
        LineComment,
        BlockComment,
        SingleQuote,
        DoubleQuote,
        Template,
    }

    fn is_ident_char(ch: char) -> bool {
        ch.is_ascii_alphanumeric() || matches!(ch, '_' | '$')
    }

    fn skip_ws_and_comments(source: &str, mut idx: usize) -> usize {
        let bytes = source.as_bytes();
        while idx < bytes.len() {
            let rest = &source[idx..];
            if let Some(ch) = rest.chars().next()
                && ch.is_whitespace()
            {
                idx += ch.len_utf8();
                continue;
            }
            if rest.starts_with("//") {
                idx += 2;
                while idx < bytes.len() && bytes[idx] != b'\n' {
                    idx += 1;
                }
                continue;
            }
            if rest.starts_with("/*") {
                idx += 2;
                if let Some(end) = source[idx..].find("*/") {
                    idx += end + 2;
                } else {
                    return bytes.len();
                }
                continue;
            }
            break;
        }
        idx
    }

    fn read_keyword(source: &str, idx: usize) -> Option<(&str, usize)> {
        let rest = &source[idx..];
        let mut end = 0;
        for ch in rest.chars() {
            if is_ident_char(ch) {
                end += ch.len_utf8();
            } else {
                break;
            }
        }
        if end == 0 {
            None
        } else {
            Some((&rest[..end], idx + end))
        }
    }

    fn find_function_end(source: &str) -> Option<usize> {
        let mut state = ScanState::Code;
        let mut escaped = false;
        let mut paren_depth = 0usize;
        let mut saw_params = false;
        let mut brace_depth = 0usize;
        let mut iter = source.char_indices().peekable();
        while let Some((idx, ch)) = iter.next() {
            match state {
                ScanState::LineComment => {
                    if ch == '\n' {
                        state = ScanState::Code;
                    }
                }
                ScanState::BlockComment => {
                    if ch == '*' && iter.peek().is_some_and(|(_, next)| *next == '/') {
                        iter.next();
                        state = ScanState::Code;
                    }
                }
                ScanState::SingleQuote => {
                    if escaped {
                        escaped = false;
                    } else if ch == '\\' {
                        escaped = true;
                    } else if ch == '\'' {
                        state = ScanState::Code;
                    }
                }
                ScanState::DoubleQuote => {
                    if escaped {
                        escaped = false;
                    } else if ch == '\\' {
                        escaped = true;
                    } else if ch == '"' {
                        state = ScanState::Code;
                    }
                }
                ScanState::Template => {
                    if escaped {
                        escaped = false;
                    } else if ch == '\\' {
                        escaped = true;
                    } else if ch == '`' {
                        state = ScanState::Code;
                    }
                }
                ScanState::Code => {
                    if ch == '/' && iter.peek().is_some_and(|(_, next)| *next == '/') {
                        iter.next();
                        state = ScanState::LineComment;
                    } else if ch == '/' && iter.peek().is_some_and(|(_, next)| *next == '*') {
                        iter.next();
                        state = ScanState::BlockComment;
                    } else if ch == '\'' {
                        state = ScanState::SingleQuote;
                        escaped = false;
                    } else if ch == '"' {
                        state = ScanState::DoubleQuote;
                        escaped = false;
                    } else if ch == '`' {
                        state = ScanState::Template;
                        escaped = false;
                    } else if brace_depth == 0 {
                        if ch == '(' {
                            paren_depth += 1;
                        } else if ch == ')' && paren_depth > 0 {
                            paren_depth -= 1;
                            if paren_depth == 0 {
                                saw_params = true;
                            }
                        } else if ch == '{' && saw_params {
                            brace_depth = 1;
                        }
                    } else if ch == '{' {
                        brace_depth += 1;
                    } else if ch == '}' {
                        brace_depth -= 1;
                        if brace_depth == 0 {
                            return Some(idx + ch.len_utf8());
                        }
                    }
                }
            }
        }
        None
    }

    let mut state = ScanState::Code;
    let mut escaped = false;
    let mut export_default_span: Option<(usize, usize, bool)> = None;
    let mut named_activate_span: Option<(usize, usize)> = None;
    let mut prev_code_char: Option<char> = None;
    let mut iter = source.char_indices().peekable();
    while let Some((idx, ch)) = iter.next() {
        match state {
            ScanState::LineComment => {
                if ch == '\n' {
                    state = ScanState::Code;
                }
            }
            ScanState::BlockComment => {
                if ch == '*' && iter.peek().is_some_and(|(_, next)| *next == '/') {
                    iter.next();
                    state = ScanState::Code;
                }
            }
            ScanState::SingleQuote => {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '\'' {
                    state = ScanState::Code;
                    prev_code_char = Some('\'');
                }
            }
            ScanState::DoubleQuote => {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    state = ScanState::Code;
                    prev_code_char = Some('"');
                }
            }
            ScanState::Template => {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '`' {
                    state = ScanState::Code;
                    prev_code_char = Some('`');
                }
            }
            ScanState::Code => {
                if ch == '/' && iter.peek().is_some_and(|(_, next)| *next == '/') {
                    iter.next();
                    state = ScanState::LineComment;
                    continue;
                }
                if ch == '/' && iter.peek().is_some_and(|(_, next)| *next == '*') {
                    iter.next();
                    state = ScanState::BlockComment;
                    continue;
                }
                if ch == '\'' {
                    state = ScanState::SingleQuote;
                    escaped = false;
                    continue;
                }
                if ch == '"' {
                    state = ScanState::DoubleQuote;
                    escaped = false;
                    continue;
                }
                if ch == '`' {
                    state = ScanState::Template;
                    escaped = false;
                    continue;
                }
                if is_ident_char(ch)
                    && !prev_code_char.is_some_and(|c| is_ident_char(c) || c == '.')
                    && let Some((word, after_word)) = read_keyword(source, idx)
                {
                    if word == "import" {
                        let next_idx = skip_ws_and_comments(source, after_word);
                        let next_ch = source[next_idx..].chars().next();
                        if matches!(next_ch, Some('{' | '*' | '\'' | '"' | '('))
                            || next_ch.is_some_and(is_ident_char)
                        {
                            bail!("Folium 音源暂不支持 client.mjs 的模块导入语句");
                        }
                    } else if word == "export" {
                        let after_export = skip_ws_and_comments(source, after_word);
                        if let Some((second, after_second)) = read_keyword(source, after_export) {
                            if second == "default" {
                                let after_default = skip_ws_and_comments(source, after_second);
                                let is_named_or_anon_fn = if let Some((third, after_third)) =
                                    read_keyword(source, after_default)
                                {
                                    if third == "function" {
                                        true
                                    } else if third == "async" {
                                        let after_async = skip_ws_and_comments(source, after_third);
                                        read_keyword(source, after_async)
                                            .is_some_and(|(w, _)| w == "function")
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                };
                                export_default_span =
                                    Some((idx, after_default, is_named_or_anon_fn));
                            } else if second == "function" {
                                let after_fn = skip_ws_and_comments(source, after_second);
                                if let Some((name, _)) = read_keyword(source, after_fn)
                                    && name == "activate"
                                {
                                    named_activate_span = Some((idx, after_export));
                                }
                            } else if second == "async" {
                                let after_async = skip_ws_and_comments(source, after_second);
                                if let Some((third, after_third)) =
                                    read_keyword(source, after_async)
                                    && third == "function"
                                {
                                    let after_fn = skip_ws_and_comments(source, after_third);
                                    if let Some((name, _)) = read_keyword(source, after_fn)
                                        && name == "activate"
                                    {
                                        named_activate_span = Some((idx, after_export));
                                    }
                                }
                            }
                        }
                    }
                    while iter.peek().is_some_and(|(pos, _)| *pos < after_word) {
                        iter.next();
                    }
                    prev_code_char = word.chars().last();
                    continue;
                }
                if !ch.is_whitespace() {
                    prev_code_char = Some(ch);
                }
            }
        }
    }

    if let Some((start, value_start, is_fn)) = export_default_span {
        let mut script = String::with_capacity(source.len() + 96);
        script.push_str(&source[..start]);
        if is_fn {
            // Preserve statement-level function declaration semantics while capturing the exported callable.
            script.push_str("const __folium_default_activate = (");
            let rest = &source[value_start..];
            if let Some(after_block) = find_function_end(rest) {
                script.push_str(&rest[..after_block]);
                script.push_str(");");
                script.push_str(&rest[after_block..]);
            } else {
                script.push_str(rest);
                script.push(')');
            }
        } else {
            script.push_str("const __folium_default_activate = ");
            script.push_str(&source[value_start..]);
        }
        script.push_str("\n;globalThis.__activateFoliumSource(__folium_default_activate);");
        return Ok(script);
    }

    if let Some((start, keep_start)) = named_activate_span {
        let mut script = String::with_capacity(source.len() + 64);
        script.push_str(&source[..start]);
        script.push_str(&source[keep_start..]);
        script.push_str("\n;globalThis.__activateFoliumSource(activate);");
        return Ok(script);
    }

    bail!("Folium client.mjs 必须导出 activate(folium)")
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
            let encrypt = at(4).as_bool().unwrap_or(true);
            let out = match mode {
                "aes-128-ecb" => aes_ecb(&input, &key, encrypt)?,
                "aes-128-cbc" => aes_cbc::<aes::Aes128>(&input, &key, &iv, encrypt)?,
                "aes-256-cbc" => aes_cbc::<aes::Aes256>(&input, &key, &iv, encrypt)?,
                _ => bail!("Unsupported AES mode"),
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
        "xml" => xml(text(at(0)), text(at(1)), at(2))?,
        _ => bail!("Unknown host operation"),
    })
}

fn aes_cbc<C>(input: &[u8], key: &[u8], iv: &[u8], encrypt: bool) -> Result<Vec<u8>>
where
    C: aes::cipher::BlockCipher + BlockEncrypt + BlockDecrypt + KeyInit,
{
    use aes::cipher::{BlockDecryptMut, block_padding::Pkcs7};
    let mut buffer = input.to_vec();
    let output = if encrypt {
        buffer.resize(input.len() + 16, 0);
        cbc::Encryptor::<C>::new_from_slices(key, iv)
            .map_err(|_| anyhow::anyhow!("AES key or IV"))?
            .encrypt_padded_mut::<Pkcs7>(&mut buffer, input.len())
            .map_err(|_| anyhow::anyhow!("AES padding"))?
    } else {
        cbc::Decryptor::<C>::new_from_slices(key, iv)
            .map_err(|_| anyhow::anyhow!("AES key or IV"))?
            .decrypt_padded_mut::<Pkcs7>(&mut buffer)
            .map_err(|_| anyhow::anyhow!("AES padding"))?
    };
    Ok(output.to_vec())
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
fn http(a: &[Value], maximum: Duration, lyrico: bool) -> Result<Value> {
    let method_val = a.first().unwrap_or(&Value::Null);
    let url_val = a.get(1).unwrap_or(&Value::Null);
    let body_val = a.get(2).unwrap_or(&Value::Null);
    let options = a.get(3).unwrap_or(&Value::Null);
    let url = reqwest::Url::parse(text(url_val))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("URL scheme")
    }
    if maximum.is_zero() {
        bail!("HTTP request timed out");
    }
    let timeout = Duration::from_millis(
        options["readTimeoutMs"]
            .as_u64()
            .or_else(|| options["timeout"].as_u64())
            .unwrap_or(12000)
            .clamp(1, 20000),
    )
    .min(maximum);
    // Redirect policy is controlled per plugin invocation.
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(
            Duration::from_millis(options["connectTimeoutMs"].as_u64().unwrap_or(8000).max(1))
                .min(timeout),
        )
        .redirect(if options["followRedirects"] == false {
            reqwest::redirect::Policy::none()
        } else {
            reqwest::redirect::Policy::limited(5)
        })
        .build()?;
    let method_str = text(method_val);
    let mut request = client
        .request(reqwest::Method::from_bytes(method_str.as_bytes())?, url)
        .timeout(timeout);
    let mut has_content_type = false;
    let mut has_user_agent = false;
    if let Some(headers) = options["headers"].as_object() {
        for (k, v) in headers {
            has_content_type |= k.eq_ignore_ascii_case("content-type");
            has_user_agent |= k.eq_ignore_ascii_case("user-agent");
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
    if !has_user_agent {
        request = request.header(
            "User-Agent",
            concat!("MusicDesk/", env!("CARGO_PKG_VERSION")),
        );
    }
    let binary = a.get(4).and_then(Value::as_bool).unwrap_or(false);
    if !method_str.eq_ignore_ascii_case("GET") {
        let body = if let Some(b) = options["bodyBase64"]
            .as_str()
            .filter(|b| !lyrico || !b.is_empty())
        {
            STANDARD.decode(b)?
        } else if options["bodyBytes"].is_array() {
            bytes(&options["bodyBytes"])
        } else if body_val.is_array() {
            bytes(body_val)
        } else {
            text(body_val).as_bytes().to_vec()
        };
        request = request.body(body);
        if !has_content_type {
            if let Some(content) = options["contentType"].as_str() {
                request = request.header("Content-Type", content)
            } else if lyrico {
                let is_bytes = options["bodyBase64"]
                    .as_str()
                    .is_some_and(|b| !b.is_empty())
                    || options["bodyBytes"].is_array()
                    || body_val.is_array();
                request = request.header(
                    "Content-Type",
                    if is_bytes {
                        "application/octet-stream"
                    } else {
                        "application/json; charset=utf-8"
                    },
                );
            }
        }
    }
    let response = request.send()?;
    let status = response.status();
    let status_message = status.canonical_reason().unwrap_or_default();
    let status = status.as_u16();
    let mut headers = serde_json::Map::new();
    for name in response.headers().keys() {
        let mut values = response
            .headers()
            .get_all(name)
            .iter()
            .filter_map(|v| v.to_str().ok());
        if lyrico {
            headers.insert(name.to_string(), json!(values.collect::<Vec<_>>()));
        } else if let Some(value) = values.next_back() {
            headers.insert(name.to_string(), json!(value));
        }
    }
    let mut body = Vec::new();
    response.take(8 * 1024 * 1024 + 1).read_to_end(&mut body)?;
    if body.len() > 8 * 1024 * 1024 {
        bail!("HTTP response too large")
    }
    if lyrico {
        return Ok(
            json!({"code":status,"message":status_message,"headers":headers,
            "body":if binary {String::new()} else {String::from_utf8_lossy(&body).into_owned()},
            "bodyBase64":if binary {STANDARD.encode(&body)} else {String::new()}}),
        );
    }
    Ok(
        json!({"statusCode":status,"statusMessage":status_message,"status":status,"code":status,"message":"","headers":headers,"body":String::from_utf8_lossy(&body),"bodyBase64":STANDARD.encode(&body)}),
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
    patches.sort_by_key(|p| (std::cmp::Reverse(p.0.start), std::cmp::Reverse(p.0.end)));
    let mut last_start = output.len();
    for (range, new) in patches {
        if range.start > range.end || range.end > last_start {
            continue;
        }
        last_start = range.start;
        output.replace_range(range, &new);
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
            custom_name: None,
            version: "1".into(),
            kind,
            enabled: true,
            capabilities: vec![],
            disabled_capabilities: vec![],
            disabled_sub_sources: vec![],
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
                std::time::Duration::from_millis(40),
                Default::default(),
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
    fn folium_source_client_registers_and_dispatches_v1_search() {
        let source = "export default function activate(folium) { folium.sources.register({ id: 'fixture', capabilities: { 'search@1': { searchSongs: async (query, limit, offset) => ({ items: [{ id: query, title: 'Fixture', artists: [], album: { name: '' }, durationMs: 1000 }], total: 1, hasMore: false }) } } }); }";
        let mut plugin = fixture(source, Kind::FoliumSource);
        plugin.sources = json!({"localId":"fixture"});
        plugin.manifest["sources"] = json!([{ "id":"fixture", "requires":["search@1"] }]);
        let registered = execute(Request {
            plugin: plugin.clone(),
            method: "inspect".into(),
            argument: json!({}),
        })
        .unwrap();
        assert_eq!(registered["registered"], json!(["fixture"]));
        let result = execute(Request {
            plugin,
            method: "searchSongs".into(),
            argument: json!({
                "sourceId":"fixture",
                "capability":"search@1",
                "args":["hello",10,0]
            }),
        })
        .unwrap();
        assert_eq!(result["items"][0]["id"], "hello");
    }
    #[test]
    fn lx_bom_host_names_timers_and_config_work_together() {
        let script = "\u{feff}const cache = new Map(), host = 1, response = 2, app = 3, runtime = 4;\n\
            const { request, inited } = lx.EVENT_NAMES;\n\
            lx.on(request, async ({ action, info }) => {\n\
              await new Promise(resolve => setTimeout(resolve, 5));\n\
              const crypto = lx.utils.crypto;\n\
              const text = Buffer.from('sample'), key = Buffer.alloc(32), iv = Buffer.alloc(16);\n\
              const roundtrip = crypto.aesDecrypt(crypto.aesEncrypt(text, 'aes-256-cbc', key, iv), 'aes-256-cbc', key, iv);\n\
              return [action, info.keyword, lx.currentScriptInfo.config.fixture, __config.fixture, roundtrip.toString(), global === self];\n\
            });\n\
            const interval = setInterval(() => { clearInterval(interval); Promise.resolve().then(() => lx.send(inited, { status: true })); }, 1);";
        let result = execute(Request {
            plugin: fixture(script, Kind::Lx),
            method: "search".into(),
            argument: json!({"source":"wy","info":{"keyword":"needle"},"config":{"fixture":"demo"}}),
        }).unwrap();
        assert_eq!(
            result,
            json!(["search", "needle", "demo", "demo", "sample", true])
        );
    }

    #[test]
    fn lx_request_serializes_objects_and_retains_raw_reply_bytes() {
        use std::io::{BufRead, BufReader};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
            let socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(10))
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(4)))
                .unwrap();
            let mut socket = BufReader::new(socket);
            let mut length = 0;
            let mut header_count = 0;
            loop {
                let mut line = String::new();
                assert!(socket.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                let line = line.to_ascii_lowercase();
                if let Some(value) = line.strip_prefix("content-length:") {
                    length = value.trim().parse::<usize>().unwrap();
                }
                if let Some(value) = line.strip_prefix("content-type:") {
                    assert_eq!(value.trim(), "application/json");
                    header_count += 1;
                }
            }
            assert_eq!(header_count, 1);
            let mut body = vec![0; length];
            std::io::Read::read_exact(&mut socket, &mut body).unwrap();
            assert_eq!(body, br#"{"prompt":"ok"}"#);
            std::io::Write::write_all(
                socket.get_mut(),
                b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{\"ok\": true}",
            )
            .unwrap();
        });
        let result = execute(Request {
            plugin: fixture(
                "lx.send('inited', {status:true}); lx.on('request', ({info}) => new Promise((resolve, reject) => lx.request(info.url, {method:'POST', headers:{'cOnTent-TyPe':'application/json'}, body:{prompt:'ok'}}, (error, reply) => error ? reject(error) : resolve([reply.statusCode, reply.statusMessage, reply.body.ok, reply.raw.toString()]))));",
                Kind::Lx,
            ),
            method: "musicUrl".into(),
            argument: json!({"source":"wy","info":{"url":format!("http://{address}/")}}),
        });
        server.join().unwrap();
        assert_eq!(result.unwrap(), json!([200, "OK", true, "{\"ok\": true}"]));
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
            "function searchSongs(){return [typeof require,Object.keys(process.env).length,typeof process.exit,typeof std,typeof os]}",
            Kind::Lyrico,
        );
        assert_eq!(
            execute(Request {
                plugin: p,
                method: "searchSongs".into(),
                argument: json!({})
            })
            .unwrap(),
            json!(["undefined", 0, "undefined", "undefined", "undefined"])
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

    #[test]
    fn folium_client_script_ignores_import_in_comments_and_strings_and_supports_async_exports() {
        let async_script = r#"
// comment mentioning import foo from 'bar'
/* block comment import { x } from 'y' */
const note = "import something from 'nowhere'";
const tpl = `import { a } from 'b'`;
export default async function activate(folium) {
  await new Promise(resolve => setTimeout(resolve, 1));
  folium.sources.register({
    id: 'fixture',
    capabilities: {
      'search@1': {
        searchSongs: async (q) => ({ items: [{ id: q, title: note, artists: [{ name: 'A' }] }] })
      }
    }
  });
}
"#;
        let mut plugin = fixture(async_script, Kind::FoliumSource);
        plugin.manifest["foliumModuleId"] = json!("async-mod");
        plugin.manifest["sources"] = json!([{"id":"fixture","requires":["search@1"]}]);
        let inspected = execute(Request {
            plugin: plugin.clone(),
            method: "inspect".into(),
            argument: json!({"sourceId":"fixture"}),
        })
        .unwrap();
        assert_eq!(inspected["registered"], json!(["fixture"]));
        let searched = execute(Request {
            plugin,
            method: "searchSongs".into(),
            argument: json!({"sourceId":"fixture","capability":"search@1","args":["ok",10,0]}),
        })
        .unwrap();
        assert_eq!(searched["items"][0]["id"], "ok");

        let arrow_script = r#"
export default async (folium) => {
  await Promise.resolve();
  folium.sources.register({ id: 'fixture', capabilities: { 'search@1': { searchSongs: async () => ({ items: [] }) } } });
};
"#;
        let mut arrow_plugin = fixture(arrow_script, Kind::FoliumSource);
        arrow_plugin.manifest["foliumModuleId"] = json!("arrow-mod");
        arrow_plugin.manifest["sources"] = json!([{"id":"fixture","requires":["search@1"]}]);
        let inspected = execute(Request {
            plugin: arrow_plugin,
            method: "inspect".into(),
            argument: json!({"sourceId":"fixture"}),
        })
        .unwrap();
        assert_eq!(inspected["registered"], json!(["fixture"]));

        let bad_import = "import x from './x.mjs';\nexport default function activate(f) {}";
        assert!(super::folium_client_script(bad_import).is_err());
    }
}
