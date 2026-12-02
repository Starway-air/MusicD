use super::{
    run_plan::RunProgress,
    system_actions::{self, SystemAction},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

const JSON_LIMIT: usize = 2 * 1024 * 1024;
const DIRECTORY_LIMIT: usize = 2_000;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(super) struct Policy {
    pub(super) capabilities: Vec<String>,
    pub(super) approved_programs: Vec<SystemAction>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(super) struct Effect {
    pub(super) detail: String,
    pub(super) program: Option<SystemAction>,
}

impl Effect {
    fn other(detail: String) -> Self {
        Self {
            detail,
            program: None,
        }
    }
}

pub(super) fn dispatch(
    operation: &str,
    args: &Value,
    dry_run: bool,
    policy: &Policy,
    effects: &mut Vec<Effect>,
) -> Option<Result<Value>> {
    let (required, require_declaration): (&[&str], bool) = match operation {
        "fs.dirStats" => (&["fs_scan"], true),
        "fs.readCsv" | "fs.findDuplicates" => (&["fs_read"], true),
        "fs.writeCsv" => (&["fs_write"], true),
        "library.inspectQuality" | "library.compareTags" | "library.batchReadTags" => {
            (&["tags_read"], true)
        }
        "fs.listDir" | "library.listFolders" => (&["fs_scan"], false),
        "fs.readJson" | "fs.readLines" | "fs.fileHash" => (&["fs_read"], false),
        "fs.writeJson" | "fs.deleteFile" | "fs.appendText" => (&["fs_write"], false),
        "fs.copyFile" => (&["fs_write", "copy"], false),
        "fs.moveFile" => (&["fs_write", "move"], false),
        "library.searchLibrary"
        | "library.readAudioInfo"
        | "library.listTracks"
        | "library.libraryStats" => (&["tags_read"], false),
        "library.removeCover" => (&["cover", "tags_write"], false),
        "http.postJson" | "http.request" => (&["http"], false),
        "http.downloadFile" => (&["http", "fs_write"], false),
        "process.run" => (&["run_program"], true),
        "app.getSettings"
        | "app.listPlugins"
        | "app.listSources"
        | "app.qualitiesFor"
        | "app.supportedAudioExtensions"
        | "utils.similarity"
        | "utils.safeFilename"
        | "utils.hashText"
        | "utils.parseFilename"
        | "utils.normalizeText"
        | "utils.regexMatch"
        | "utils.regexReplace"
        | "utils.formatDuration"
        | "utils.parseDuration"
        | "utils.now" => (&[], false),
        _ => return None,
    };
    if !required.is_empty()
        && (require_declaration || !policy.capabilities.is_empty())
        && !required.iter().any(|name| {
            policy
                .capabilities
                .iter()
                .any(|capability| capability == name)
        })
    {
        return Some(Err(anyhow::anyhow!(
            "{operation} 需要声明 @capabilities {}",
            required.join(" 或 ")
        )));
    }
    if operation == "http.downloadFile" && !policy.capabilities.is_empty() {
        let has_http = policy.capabilities.iter().any(|c| c == "http");
        let has_write = policy.capabilities.iter().any(|c| c == "fs_write");
        if !has_http || !has_write {
            return Some(Err(anyhow::anyhow!(
                "http.downloadFile 需要同时声明 @capabilities http 和 fs_write"
            )));
        }
    }
    Some((|| match operation {
        "fs.listDir" => list_dir(path(args, "dir")?, optional_bool(args, "recursive")?),
        "fs.readJson" => Ok(serde_json::from_slice(&read_limited(fs::File::open(path(
            args, "path",
        )?)?)?)
        .context("文件内容不是有效 JSON")?),
        "fs.readLines" => read_lines(args),
        "fs.fileHash" => file_hash(args),
        "fs.readCsv" => read_csv(args),
        "fs.writeCsv" => write_csv(args, dry_run, effects),
        "fs.dirStats" => dir_stats(args),
        "fs.findDuplicates" => find_duplicates(args),
        "fs.writeJson" => {
            let target = destination(path(args, "path")?)?;
            let overwrite = optional_bool(args, "overwrite")?;
            let data = json_bytes(args.get("data").context("缺少 JSON 数据")?)?;
            check_destination(&target, overwrite)?;
            if dry_run {
                record(
                    effects,
                    Effect::other(format!(
                        "写入 JSON · {}（覆盖：{overwrite}）",
                        target.display()
                    )),
                )?;
            } else {
                stage_file(&target, overwrite, |output| {
                    output.write_all(&data)?;
                    Ok(())
                })?;
            }
            Ok(json!({"path": target, "bytes": data.len(), "dryRun": dry_run}))
        }
        "fs.deleteFile" => delete_file(args, dry_run, effects),
        "fs.appendText" => append_text(args, dry_run, effects),
        "fs.copyFile" | "fs.moveFile" => transfer(operation, args, dry_run, effects),
        "library.searchLibrary" => search_library(args),
        "library.listFolders" => Ok(json!(crate::settings::load_settings().library_folders)),
        "library.readAudioInfo" => read_audio_info(args),
        "library.inspectQuality" => inspect_quality(args),
        "library.compareTags" => compare_tags(args),
        "library.batchReadTags" => batch_read_tags(args),
        "library.removeCover" => remove_cover(args, dry_run, effects),
        "library.listTracks" => list_library_tracks(args),
        "library.libraryStats" => library_stats(),
        "http.postJson" => post_json(args, dry_run, effects),
        "http.request" => http_request(args, dry_run, effects),
        "http.downloadFile" => http_download_file(args, dry_run, effects),
        "process.run" => run_program(args, dry_run, policy, effects),
        "app.getSettings" => app_get_settings(),
        "app.listPlugins" => app_list_plugins(),
        "app.listSources" => list_sources(args),
        "app.qualitiesFor" => app_qualities_for(args),
        "app.supportedAudioExtensions" => Ok(json!([
            "mp3", "flac", "m4a", "mp4", "ogg", "opus", "wav", "aiff", "aif", "wma"
        ])),
        "utils.similarity" => {
            let a = args["a"].as_str().unwrap_or_default();
            let b = args["b"].as_str().unwrap_or_default();
            Ok(json!(crate::matching::similarity(a, b)))
        }
        "utils.safeFilename" => {
            let song = crate::domain::Song {
                provider_id: "utils",
                platform: "netease",
                source_name: "",
                id: String::new(),
                title: args["title"].as_str().unwrap_or_default().to_owned(),
                artist: args["artist"].as_str().unwrap_or_default().to_owned(),
                album: String::new(),
                duration_seconds: None,
                cover_url: None,
            };
            let format = args["format"].as_str().unwrap_or("mp3");
            Ok(json!(crate::domain::safe_filename(&song, format)))
        }
        "utils.hashText" => {
            use sha2::{Digest, Sha256};
            let text = args["text"].as_str().unwrap_or_default();
            Ok(json!(hex::encode(Sha256::digest(text.as_bytes()))))
        }
        "utils.parseFilename" => parse_filename(args),
        "utils.normalizeText" => normalize_text(args),
        "utils.regexMatch" | "utils.regexReplace" => regex_operation(operation, args),
        "utils.formatDuration" => format_duration(args),
        "utils.parseDuration" => parse_duration(args),
        "utils.now" => {
            let now = chrono::Local::now();
            Ok(
                json!({"unixSeconds": now.timestamp(), "unixMs": now.timestamp_millis(),
                "iso8601": now.to_rfc3339(), "localDate": now.format("%Y-%m-%d").to_string(),
                "localTime": now.format("%H:%M:%S").to_string()}),
            )
        }
        _ => unreachable!(),
    })())
}

fn path<'input>(args: &'input Value, key: &str) -> Result<&'input Path> {
    let value = args[key]
        .as_str()
        .filter(|value| !value.trim().is_empty() && !value.contains('\0'))
        .with_context(|| format!("{key} 必须是非空路径"))?;
    Ok(Path::new(value))
}

fn optional_bool(args: &Value, key: &str) -> Result<bool> {
    args.get(key).map_or(Ok(false), |value| {
        value
            .as_bool()
            .with_context(|| format!("{key} 必须是布尔值"))
    })
}

fn read_limited(input: impl Read) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    input.take(JSON_LIMIT as u64 + 1).read_to_end(&mut buffer)?;
    if buffer.len() > JSON_LIMIT {
        bail!("文件内容超过 2 MiB");
    }
    Ok(buffer)
}

fn json_bytes(value: &Value) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > JSON_LIMIT {
        bail!("JSON 内容超过 2 MiB");
    }
    Ok(bytes)
}

fn list_dir(directory: &Path, recursive: bool) -> Result<Value> {
    let root = directory.canonicalize()?;
    let mut pending = vec![root];
    let mut rows = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory)? {
            if rows.len() == DIRECTORY_LIMIT {
                bail!("目录条目超过 {DIRECTORY_LIMIT} 项，请缩小范围");
            }
            let entry = entry?;
            let metadata = entry.metadata()?;
            let kind = metadata.file_type();
            let entry_path = entry.path();
            let is_link = super::run_plan::is_link(&metadata);
            if recursive && kind.is_dir() && !is_link {
                pending.push(entry_path.clone());
            }
            rows.push(json!({
                "path": entry_path, "name": entry.file_name().to_string_lossy(),
                "kind": if is_link { "link" } else if kind.is_dir() { "directory" } else if kind.is_file() { "file" } else { "other" },
                "size_bytes": metadata.len(),
                "modified_seconds": metadata.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map(|elapsed| elapsed.as_secs()),
            }));
        }
    }
    rows.sort_unstable_by(|left, right| left["path"].as_str().cmp(&right["path"].as_str()));
    Ok(Value::Array(rows))
}

fn destination(path: &Path) -> Result<PathBuf> {
    destination_for_transfer(path, false)
}

fn destination_for_transfer(path: &Path, allow_missing_parent: bool) -> Result<PathBuf> {
    let name = path.file_name().context("目标必须是文件路径")?;
    if !super::input_validation::valid_file_name(name.to_str().context("目标文件名不是有效文本")?)
    {
        bail!("目标文件名无效：{}", path.display());
    }
    let absolute = std::path::absolute(path)?;
    let mut parent = absolute
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut missing = Vec::new();
    let mut resolved = loop {
        match fs::symlink_metadata(parent) {
            Ok(metadata) if metadata.is_dir() && !super::run_plan::is_link(&metadata) => {
                break parent.canonicalize()?;
            }
            Ok(_) => bail!("目标父路径不是普通目录：{}", parent.display()),
            Err(error) if allow_missing_parent && error.kind() == std::io::ErrorKind::NotFound => {
                let component = parent
                    .file_name()
                    .and_then(|part| part.to_str())
                    .filter(|part| super::input_validation::valid_file_name(part))
                    .context("目标目录名称无效")?;
                missing.push(component);
                parent = parent.parent().context("目标缺少上级目录")?;
            }
            Err(error) => return Err(error).context("目标目录不存在或不可访问"),
        }
    };
    resolved.extend(missing.into_iter().rev());
    Ok(resolved.join(name))
}

fn check_destination(target: &Path, overwrite: bool) -> Result<()> {
    match fs::symlink_metadata(target) {
        Ok(metadata) if overwrite && metadata.is_file() && !super::run_plan::is_link(&metadata) => {
            Ok(())
        }
        Ok(_) => bail!("目标文件已存在或不可覆盖：{}", target.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn transfer(
    operation: &str,
    args: &Value,
    dry_run: bool,
    effects: &mut Vec<Effect>,
) -> Result<Value> {
    let source = path(args, "src")?;
    let metadata = fs::symlink_metadata(source)?;
    if !metadata.is_file() || super::run_plan::is_link(&metadata) {
        bail!("来源必须是普通文件");
    }
    let source = source.canonicalize()?;
    let target = destination_for_transfer(path(args, "dst")?, dry_run)?;
    let overwrite = optional_bool(args, "overwrite")?;
    check_destination(&target, overwrite)?;
    if target
        .canonicalize()
        .is_ok_and(|path| super::path_key(&path) == super::path_key(&source))
    {
        bail!("来源与目标不能是同一文件");
    }
    let moving = operation == "fs.moveFile";
    if dry_run {
        record(
            effects,
            Effect::other(format!(
                "{} · {} → {}（覆盖：{overwrite}）",
                if moving { "移动" } else { "复制" },
                source.display(),
                target.display()
            )),
        )?;
    } else if moving {
        match publish_file(&source, &target, overwrite) {
            Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {
                copy_file(&source, &target, overwrite, &metadata)?;
                fs::remove_file(&source).context("目标已复制，但无法删除源文件")?;
            }
            result => result?,
        }
    } else {
        copy_file(&source, &target, overwrite, &metadata)?;
    }
    Ok(json!({"src": source, "dst": target, "bytes": metadata.len(), "dryRun": dry_run}))
}

fn copy_file(source: &Path, target: &Path, overwrite: bool, metadata: &fs::Metadata) -> Result<()> {
    stage_file(target, overwrite, |output| {
        std::io::copy(&mut fs::File::open(source)?, output)?;
        output.set_permissions(metadata.permissions())?;
        Ok(())
    })
}

#[cfg_attr(windows, allow(clippy::permissions_set_readonly_false))]
fn stage_file(
    target: &Path,
    overwrite: bool,
    write: impl FnOnce(&mut fs::File) -> Result<()>,
) -> Result<()> {
    let temporary = target.with_file_name(format!(".musicdesk-{}.tmp", super::new_id()));
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = write(&mut output).and_then(|()| Ok(output.sync_all()?));
    drop(output);
    let result = result.and_then(|()| Ok(publish_file(&temporary, target, overwrite)?));
    if result.is_err() {
        if let Ok(metadata) = fs::metadata(&temporary)
            && metadata.permissions().readonly()
        {
            #[cfg(windows)]
            {
                let mut permissions = metadata.permissions();
                permissions.set_readonly(false);
                let _ = fs::set_permissions(&temporary, permissions);
            }
        }
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(windows)]
fn publish_file(source: &Path, target: &Path, overwrite: bool) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    let source = wide(source);
    let target = wide(target);
    let flags = MOVEFILE_WRITE_THROUGH
        | if overwrite {
            MOVEFILE_REPLACE_EXISTING
        } else {
            0
        };
    if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), flags) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn publish_file(source: &Path, target: &Path, overwrite: bool) -> std::io::Result<()> {
    if overwrite {
        fs::rename(source, target)
    } else {
        fs::hard_link(source, target).and_then(|()| fs::remove_file(source))
    }
}

pub(super) fn search_library(args: &Value) -> Result<Value> {
    let query = args["query"].as_str().context("query 必须是文本")?;
    if query.len() > 512 {
        bail!("query 最多 512 字节");
    }
    let limit = args
        .get("limit")
        .map_or(Ok(20), |value| {
            value.as_u64().context("limit 必须是非负整数")
        })?
        .min(50) as usize;
    let tracks = crate::index::LibraryIndex::search_summary(query, limit)?;
    Ok(json!(
        tracks
            .into_iter()
            .map(|track| json!({
                "path": track.path, "title": track.title, "artist": track.artist,
                "album": track.album, "duration_seconds": track.duration_seconds,
            }))
            .collect::<Vec<_>>()
    ))
}

fn post_json(args: &Value, dry_run: bool, effects: &mut Vec<Effect>) -> Result<Value> {
    let url = reqwest::Url::parse(args["url"].as_str().context("url 必须是文本")?)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("仅支持无凭据的 HTTP/HTTPS 地址");
    }
    let body = json_bytes(args.get("body").context("缺少 POST JSON 请求体")?)?;
    let mut headers = reqwest::header::HeaderMap::new();
    if let Some(values) = args.get("headers") {
        for (name, value) in values.as_object().context("headers 必须是对象")? {
            let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())?;
            let value = reqwest::header::HeaderValue::from_str(
                value.as_str().context("请求头必须是文本")?,
            )?;
            headers.insert(name, value);
        }
    }
    if dry_run {
        record(
            effects,
            Effect::other(format!(
                "POST JSON · {}（{} 字节）",
                url.origin().ascii_serialization(),
                body.len()
            )),
        )?;
        return Ok(json!({"dryRun": true, "status": null, "data": null, "bytes": body.len()}));
    }
    headers.insert(
        reqwest::header::CONTENT_TYPE,
        reqwest::header::HeaderValue::from_static("application/json"),
    );
    // This mutating request must not follow redirects with a request body.
    let client = reqwest::blocking::Client::builder()
        .pool_idle_timeout(Duration::from_secs(90))
        .pool_max_idle_per_host(8)
        .connect_timeout(Duration::from_secs(15))
        .user_agent("MusicDesk/1.0")
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let response = client
        .post(url)
        .timeout(Duration::from_secs(20))
        .headers(headers)
        .body(body)
        .send()
        .map_err(reqwest::Error::without_url)?;
    let status = response.status();
    if !status.is_success() {
        bail!("HTTP POST 失败：状态码 {}", status.as_u16());
    }
    let data: Value =
        serde_json::from_slice(&read_limited(response)?).context("POST 响应不是有效 JSON")?;
    Ok(json!({"dryRun": false, "status": status.as_u16(), "data": data}))
}

fn record(effects: &mut Vec<Effect>, effect: Effect) -> Result<()> {
    if !effects.contains(&effect) {
        if effects.len() >= 512 {
            bail!("动作预览操作明细超出 512 项");
        }
        effects.push(effect);
    }
    Ok(())
}

fn run_program(
    args: &Value,
    dry_run: bool,
    policy: &Policy,
    effects: &mut Vec<Effect>,
) -> Result<Value> {
    if !dry_run && policy.approved_programs.is_empty() {
        bail!("外部程序未经权限审查授权");
    }
    let action = system_actions::prepare_script_program(
        &args["program"],
        args.get("args"),
        args.get("options"),
    )?;
    if dry_run {
        let preview = action.preview();
        record(
            effects,
            Effect {
                detail: preview.clone(),
                program: Some(action),
            },
        )?;
        return Ok(
            json!({"dryRun": true, "preview": preview, "exit_code": null, "stdout": "", "stderr": ""}),
        );
    }
    if !policy.approved_programs.contains(&action) {
        bail!("当前程序、参数、工作目录或超时与已授权预览不符");
    }
    let output = action.execute(&RunProgress::default())?;
    Ok(
        json!({"dryRun": false, "exit_code": output.exit_code, "stdout": output.stdout, "stderr": output.stderr, "message": output.message}),
    )
}

fn read_lines(args: &Value) -> Result<Value> {
    let source = path(args, "path")?;
    let bytes = read_limited(fs::File::open(source)?)?;
    let text = String::from_utf8(bytes).context("文件不是有效的 UTF-8 文本")?;
    let skip_empty = optional_bool(args, "skipEmpty")?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(50_000)
        .clamp(1, 50_000) as usize;
    let lines: Vec<String> = text
        .lines()
        .map(|line| line.trim_end_matches('\r').to_owned())
        .filter(|line| !skip_empty || !line.trim().is_empty())
        .take(limit)
        .collect();
    Ok(json!(lines))
}

fn delimiter(args: &Value) -> Result<char> {
    match args.get("delimiter") {
        None => Ok(','),
        Some(value) => match value.as_str() {
            Some(",") => Ok(','),
            Some(";") => Ok(';'),
            Some("\t") => Ok('\t'),
            _ => bail!("delimiter 必须为逗号、分号或制表符"),
        },
    }
}

fn parse_csv(
    text: &str,
    delimiter: char,
    mut emit: impl FnMut(Vec<String>) -> Result<()>,
) -> Result<()> {
    let mut chars = text.chars().peekable();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut closed = false;
    while let Some(character) = chars.next() {
        if quoted {
            match character {
                '"' if chars.next_if_eq(&'"').is_some() => field.push('"'),
                '"' => {
                    quoted = false;
                    closed = true;
                }
                _ => field.push(character),
            }
            continue;
        }
        match character {
            '\n' | '\r' => {
                if character == '\r' {
                    chars.next_if_eq(&'\n');
                }
                row.push(std::mem::take(&mut field));
                emit(std::mem::take(&mut row))?;
                closed = false;
            }
            value if value == delimiter => {
                row.push(std::mem::take(&mut field));
                if row.len() >= 1024 {
                    bail!("CSV 每行最多支持 1024 列");
                }
                closed = false;
            }
            '"' if !closed && field.is_empty() => quoted = true,
            '"' => bail!("CSV 引号必须从字段起始位置开始"),
            _ if closed => bail!("CSV 结束引号后应为分隔符或换行"),
            value => field.push(value),
        }
    }
    if quoted {
        bail!("CSV 字段缺少结束引号");
    }
    if closed || !row.is_empty() || !field.is_empty() {
        row.push(field);
        emit(row)?;
    }
    Ok(())
}

fn validate_csv_headers(headers: &[String]) -> Result<()> {
    let mut names = HashSet::new();
    if headers
        .iter()
        .any(|name| name == "_extra" || !names.insert(name))
    {
        bail!("CSV 表头不能重复或使用保留列名 _extra");
    }
    Ok(())
}

fn read_csv(args: &Value) -> Result<Value> {
    let text = read_utf8_file(path(args, "path")?)?;
    let has_header = args.get("hasHeader").is_none() || optional_bool(args, "hasHeader")?;
    let limit = args["limit"].as_u64().unwrap_or(1000).clamp(1, 5000) as usize;
    let mut headers = None;
    let mut rows = Vec::new();
    let mut total_rows = 0;
    let mut remaining = JSON_LIMIT;
    parse_csv(
        text.trim_start_matches('\u{feff}'),
        delimiter(args)?,
        |row| {
            if has_header && headers.is_none() {
                validate_csv_headers(&row)?;
                headers = Some(row);
                return Ok(());
            }
            total_rows += 1;
            if rows.len() < limit && remaining > 0 {
                let value = if let Some(headers) = &headers {
                    let mut object: serde_json::Map<_, _> = headers
                        .iter()
                        .enumerate()
                        .map(|(index, key)| {
                            (
                                key.clone(),
                                json!(row.get(index).map_or("", String::as_str)),
                            )
                        })
                        .collect();
                    if row.len() > headers.len() {
                        object.insert("_extra".into(), json!(&row[headers.len()..]));
                    }
                    Value::Object(object)
                } else {
                    json!(row)
                };
                let size = serde_json::to_vec(&value)?.len() + 1;
                if size <= remaining {
                    rows.push(value);
                    remaining -= size;
                } else {
                    remaining = 0;
                }
            }
            Ok(())
        },
    )?;
    Ok(json!({"headers": headers.unwrap_or_default(), "rows": rows,
        "totalRows": total_rows, "truncated": total_rows > rows.len()}))
}

fn write_csv_row<'cell>(
    data: &mut String,
    cells: impl IntoIterator<Item = &'cell Value>,
    delimiter: char,
) -> Result<()> {
    for (index, cell) in cells.into_iter().enumerate() {
        if index >= 1024 {
            bail!("CSV 每行最多支持 1024 列");
        }
        if index > 0 {
            data.push(delimiter);
        }
        let text = match cell {
            Value::Null => std::borrow::Cow::Borrowed(""),
            Value::String(text) => std::borrow::Cow::Borrowed(text.as_str()),
            value => std::borrow::Cow::Owned(value.to_string()),
        };
        let quote = text.is_empty() || text.contains([delimiter, '"', '\r', '\n']);
        if quote {
            data.push('"');
        }
        for character in text.chars() {
            if character == '"' {
                data.push('"');
            }
            data.push(character);
        }
        if quote {
            data.push('"');
        }
        if data.len() > JSON_LIMIT {
            bail!("CSV 内容超过 2 MiB");
        }
    }
    data.push_str("\r\n");
    if data.len() > JSON_LIMIT {
        bail!("CSV 内容超过 2 MiB");
    }
    Ok(())
}

fn write_csv(args: &Value, dry_run: bool, effects: &mut Vec<Effect>) -> Result<Value> {
    let target = destination(path(args, "path")?)?;
    let overwrite = optional_bool(args, "overwrite")?;
    check_destination(&target, overwrite)?;
    let delimiter = delimiter(args)?;
    let rows = args["rows"].as_array().context("rows 必须是数组")?;
    let headers = match args.get("headers") {
        Some(value) => serde_json::from_value::<Vec<String>>(value.clone())
            .context("headers 必须是字符串数组")?,
        None => {
            let mut seen = HashSet::new();
            rows.iter()
                .filter_map(Value::as_object)
                .flat_map(|row| row.keys())
                .filter(|key| key.as_str() != "_extra" && seen.insert(*key))
                .cloned()
                .collect()
        }
    };
    validate_csv_headers(&headers)?;
    let mut data = String::new();
    if !headers.is_empty() {
        let values: Vec<_> = headers.iter().map(|header| json!(header)).collect();
        write_csv_row(&mut data, &values, delimiter)?;
    }
    for row in rows {
        if let Some(cells) = row.as_array() {
            write_csv_row(&mut data, cells, delimiter)?;
        } else if let Some(object) = row.as_object().filter(|_| !headers.is_empty()) {
            let extra = object
                .get("_extra")
                .map(|value| value.as_array().context("_extra 必须是数组"))
                .transpose()?;
            write_csv_row(
                &mut data,
                headers
                    .iter()
                    .map(|key| &row[key])
                    .chain(extra.into_iter().flatten()),
                delimiter,
            )?;
        } else {
            bail!("CSV 行必须是数组或带表头的对象");
        }
    }
    if dry_run {
        record(
            effects,
            Effect::other(format!(
                "写入 CSV · {}（覆盖：{overwrite}）",
                target.display()
            )),
        )?;
    } else {
        stage_file(&target, overwrite, |output| {
            output.write_all(data.as_bytes())?;
            Ok(())
        })?;
    }
    Ok(
        json!({"ok": true, "path": target, "rows": rows.len(), "bytes": data.len(), "dryRun": dry_run}),
    )
}

fn scan_entries(
    directory: &Path,
    recursive: bool,
    mut visit: impl FnMut(PathBuf, fs::Metadata) -> bool,
) -> Result<bool> {
    let mut pending = vec![directory.to_owned()];
    let mut visited = 0;
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory)? {
            if visited == 20_000 {
                return Ok(true);
            }
            visited += 1;
            let entry = entry?;
            let metadata = entry.metadata()?;
            if super::run_plan::is_link(&metadata) {
                continue;
            }
            let path = entry.path();
            if recursive && metadata.is_dir() {
                pending.push(path.clone());
            }
            if !visit(path, metadata) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn dir_stats(args: &Value) -> Result<Value> {
    let directory = path(args, "dir")?.canonicalize()?;
    let recursive = args.get("recursive").is_none() || optional_bool(args, "recursive")?;
    let (mut files, mut dirs, mut audio, mut bytes) = (0, 0, 0, 0u64);
    let mut extensions = BTreeMap::new();
    let truncated = scan_entries(&directory, recursive, |path, metadata| {
        if metadata.is_dir() {
            dirs += 1;
        }
        if metadata.is_file() {
            files += 1;
            audio += usize::from(crate::domain::supported_audio_path(&path));
            bytes = bytes.saturating_add(metadata.len());
            *extensions.entry(extension(&path)).or_insert(0) += 1;
        }
        true
    })?;
    Ok(
        json!({"dir": directory.to_string_lossy(), "fileCount": files, "dirCount": dirs,
        "audioCount": audio, "totalBytes": bytes, "truncated": truncated, "extensions": extensions}),
    )
}

fn find_duplicates(args: &Value) -> Result<Value> {
    const FILE_LIMIT: u64 = 256 * 1024 * 1024;
    const HASH_BUDGET: u64 = 1024 * 1024 * 1024;
    let directory = path(args, "dir")?.canonicalize()?;
    let mode = args["mode"].as_str().unwrap_or("hash");
    if !matches!(mode, "hash" | "name_size") {
        bail!("mode 必须为 hash 或 name_size");
    }
    let extensions = args
        .get("extensions")
        .map(|value| {
            let entries: Vec<String> =
                serde_json::from_value(value.clone()).context("extensions 必须是字符串数组")?;
            Ok::<_, anyhow::Error>(
                entries
                    .into_iter()
                    .map(|value| value.trim().trim_start_matches('.').to_ascii_lowercase())
                    .collect::<HashSet<_>>(),
            )
        })
        .transpose()?
        .unwrap_or_default();
    let limit = args["limitFiles"].as_u64().unwrap_or(2000).clamp(1, 2000);
    let mut scanned = 0;
    let mut buckets = BTreeMap::<_, Vec<PathBuf>>::new();
    let mut skipped_large = 0;
    let mut truncated = scan_entries(&directory, true, |path, metadata| {
        if !metadata.is_file() {
            return true;
        }
        if scanned == limit {
            return false;
        }
        scanned += 1;
        if !extensions.is_empty() && !extensions.contains(&extension(&path)) {
            return true;
        }
        if mode == "hash" && metadata.len() > FILE_LIMIT {
            skipped_large += 1;
            return true;
        }
        let name = if mode == "name_size" {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
        } else {
            String::new()
        };
        buckets
            .entry((metadata.len(), name))
            .or_default()
            .push(path);
        true
    })?;
    let mut groups = Vec::new();
    let mut wasted_bytes = 0u64;
    let mut budget = HASH_BUDGET;
    for ((size, name), paths) in buckets.into_iter().filter(|(_, paths)| paths.len() > 1) {
        let mut matches = BTreeMap::<_, Vec<PathBuf>>::new();
        if mode == "name_size" {
            matches.insert(format!("{name}:{size}"), paths);
        } else {
            let cost = size.saturating_mul(paths.len() as u64);
            if cost > budget {
                truncated = true;
                continue;
            }
            budget -= cost;
            for path in paths {
                matches
                    .entry(hash_file(&path, size, FILE_LIMIT)?)
                    .or_default()
                    .push(path);
            }
        }
        for (key, mut paths) in matches.into_iter().filter(|(_, paths)| paths.len() > 1) {
            paths.sort_unstable();
            wasted_bytes =
                wasted_bytes.saturating_add(size.saturating_mul((paths.len() - 1) as u64));
            let files: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
            groups.push(json!({"key": key, "sizeBytes": size, "files": files}));
        }
    }
    Ok(
        json!({"dir": directory.to_string_lossy(), "scannedFiles": scanned, "groupCount": groups.len(),
        "wastedBytes": wasted_bytes, "groups": groups, "truncated": truncated, "skippedLargeFiles": skipped_large}),
    )
}

fn hash_file(path: &Path, size: u64, limit: u64) -> Result<String> {
    use sha2::{Digest, Sha256};
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() || size > limit {
        bail!("仅支持大小限制内的普通文件");
    }
    let mut input = file.take(size + 1);
    let mut hasher = Sha256::new();
    let mut read = 0;
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        read += count as u64;
        hasher.update(&buffer[..count]);
    }
    if read != size {
        bail!("计算哈希时文件大小已变化：{}", path.display());
    }
    Ok(hex::encode(hasher.finalize()))
}

fn file_hash(args: &Value) -> Result<Value> {
    const MAX_HASH_BYTES: u64 = 512 * 1024 * 1024;
    let source = path(args, "path")?;
    let meta = fs::metadata(source)?;
    if !meta.is_file() {
        bail!("只能计算普通文件的哈希：{}", source.display());
    }
    if meta.len() > MAX_HASH_BYTES {
        bail!("文件超过 512 MiB 哈希计算上限");
    }
    Ok(json!({
        "path": source,
        "algorithm": "sha256",
        "hash": hash_file(source, meta.len(), MAX_HASH_BYTES)?,
        "sizeBytes": meta.len(),
    }))
}

fn delete_file(args: &Value, dry_run: bool, effects: &mut Vec<Effect>) -> Result<Value> {
    let target = path(args, "path")?;
    let meta = fs::symlink_metadata(target)?;
    if !meta.is_file() || super::run_plan::is_link(&meta) {
        bail!("只能删除普通文件：{}", target.display());
    }
    let canonical = target.canonicalize()?;
    if dry_run {
        record(
            effects,
            Effect::other(format!("删除文件 · {}", canonical.display())),
        )?;
    } else {
        fs::remove_file(&canonical)?;
    }
    Ok(json!({"ok": true, "path": canonical, "bytes": meta.len(), "dryRun": dry_run}))
}

fn append_text(args: &Value, dry_run: bool, effects: &mut Vec<Effect>) -> Result<Value> {
    let target = destination(path(args, "path")?)?;
    let content = args["content"].as_str().context("content 必须是文本")?;
    if content.len() > JSON_LIMIT {
        bail!("追加文本超过 2 MiB 上限");
    }
    if let Ok(meta) = fs::symlink_metadata(&target)
        && (!meta.is_file() || super::run_plan::is_link(&meta))
    {
        bail!("目标不是普通文件：{}", target.display());
    }
    if dry_run {
        record(
            effects,
            Effect::other(format!(
                "追加文本 · {}（{} 字节）",
                target.display(),
                content.len()
            )),
        )?;
    } else {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&target)?;
        file.write_all(content.as_bytes())?;
    }
    Ok(json!({"ok": true, "path": target, "bytes": content.len(), "dryRun": dry_run}))
}

fn read_audio_info(args: &Value) -> Result<Value> {
    let source = path(args, "path")?;
    let (tagged, meta) = open_audio(source)?;
    Ok(audio_properties(source, &tagged, &meta))
}

fn open_audio(source: &Path) -> Result<(lofty::file::TaggedFile, fs::Metadata)> {
    let meta = fs::metadata(source)?;
    if !meta.is_file() {
        bail!("音频路径必须是普通文件");
    }
    let tagged = lofty::read_from_path(source)
        .with_context(|| format!("无法解析音频属性：{}", source.display()))?;
    Ok((tagged, meta))
}

fn lossless_extension(ext: &str) -> bool {
    matches!(
        ext,
        "flac" | "wav" | "aiff" | "aif" | "alac" | "ape" | "dsf" | "dff" | "wv"
    )
}

fn audio_properties(source: &Path, tagged: &lofty::file::TaggedFile, meta: &fs::Metadata) -> Value {
    use lofty::{
        config::ParseOptions,
        file::{AudioFile, FileType, TaggedFileExt},
        mp4::{Mp4Codec, Mp4File},
    };
    let props = tagged.properties();
    let ext = extension(source);
    let lossless = match tagged.file_type() {
        FileType::Mp4 => fs::File::open(source)
            .ok()
            .and_then(|mut file| {
                Mp4File::read_from(&mut file, ParseOptions::new().read_tags(false)).ok()
            })
            .and_then(|file| file.properties().codec())
            .map_or_else(
                || lossless_extension(&ext),
                |codec| matches!(codec, Mp4Codec::ALAC | Mp4Codec::FLAC),
            ),
        FileType::Flac | FileType::Wav | FileType::Aiff | FileType::Ape | FileType::WavPack => true,
        FileType::Custom(_) => lossless_extension(&ext),
        _ => false,
    };
    json!({
        "path": source,
        "extension": ext,
        "fileType": format!("{:?}", tagged.file_type()),
        "lossless": lossless,
        "sizeBytes": meta.len(),
        "durationSeconds": props.duration().as_secs(),
        "durationMs": props.duration().as_millis() as u64,
        "audioBitrateKbps": props.audio_bitrate(),
        "overallBitrateKbps": props.overall_bitrate(),
        "sampleRateHz": props.sample_rate(),
        "bitDepth": props.bit_depth(),
        "channels": props.channels(),
        "tagCount": tagged.tags().len(),
    })
}

fn quality_from_audio(
    info: &Value,
    tagged: &lofty::file::TaggedFile,
    has_lyrics: bool,
    writable: bool,
) -> Value {
    use lofty::{file::TaggedFileExt, tag::Accessor};
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let missing: Vec<_> = [
        ("title", tag.and_then(Accessor::title)),
        ("artist", tag.and_then(Accessor::artist)),
        ("album", tag.and_then(Accessor::album)),
    ]
    .into_iter()
    .filter_map(|(field, value)| {
        value
            .is_none_or(|value| value.trim().is_empty())
            .then_some(field)
    })
    .collect();
    let lossless = info["lossless"] == true;
    let tier = if lossless {
        if info["sampleRateHz"].as_u64().unwrap_or(0) >= 96_000
            || info["bitDepth"].as_u64().unwrap_or(0) >= 24
        {
            "hires"
        } else {
            "lossless"
        }
    } else if info["audioBitrateKbps"].as_u64().unwrap_or(0) >= 256 {
        "high"
    } else {
        "standard"
    };
    let mut result = info.clone();
    result["tier"] = json!(tier);
    result["hasCover"] = json!(tagged.tags().iter().any(|tag| !tag.pictures().is_empty()));
    result["hasLyrics"] = json!(has_lyrics);
    result["missingCoreFields"] = json!(missing);
    result["writable"] = json!(writable);
    result
}

fn embedded_lyrics(tagged: &lofty::file::TaggedFile) -> Option<&str> {
    use lofty::{file::TaggedFileExt, tag::ItemKey};
    tagged
        .primary_tag()
        .into_iter()
        .chain(tagged.tags())
        .find_map(|tag| {
            [ItemKey::Lyrics, ItemKey::UnsyncLyrics]
                .into_iter()
                .filter_map(|key| tag.get_string(key))
                .find(|value| !value.trim().is_empty())
        })
}

fn sidecar_lyrics(source: &Path) -> impl Iterator<Item = PathBuf> {
    [
        crate::library::sidecar_lrc_path(source),
        source.with_extension("ttml"),
    ]
    .into_iter()
    .filter(move |path| path != source && path.is_file())
}

pub(super) fn read_utf8_file(source: &Path) -> Result<String> {
    let meta = fs::metadata(source)?;
    if !meta.is_file() {
        bail!("路径必须指向普通文件");
    }
    String::from_utf8(read_limited(fs::File::open(source)?)?).context("文件不是 UTF-8 文本")
}

fn inspect_quality(args: &Value) -> Result<Value> {
    let source = path(args, "path")?;
    let (tagged, meta) = open_audio(source)?;
    let has_lyrics = embedded_lyrics(&tagged).is_some()
        || sidecar_lyrics(source).any(|sidecar| {
            read_utf8_file(&sidecar).is_ok_and(|text| {
                !text
                    .trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
                    .is_empty()
            })
        });
    Ok(quality_from_audio(
        &audio_properties(source, &tagged, &meta),
        &tagged,
        has_lyrics,
        !meta.permissions().readonly(),
    ))
}

pub(super) fn inspect_audio_file(args: &Value) -> Result<Value> {
    use lofty::file::TaggedFileExt;
    let source = path(args, "path")?;
    let (tagged, meta) = open_audio(source)?;
    let lyrics = embedded_lyrics(&tagged);
    let embedded = lyrics.map(lyrics_quality);
    let sidecars: Vec<_> = sidecar_lyrics(source)
        .map(|path| match read_utf8_file(&path) {
            Ok(text) => json!({"path": path, "quality": lyrics_quality(&text)}),
            Err(error) => json!({"path": path, "error": error.to_string()}),
        })
        .collect();
    let has_lyrics = embedded.is_some()
        || sidecars.iter().any(|sidecar| {
            sidecar["quality"]["lineCount"]
                .as_u64()
                .is_some_and(|count| count > 0)
        });
    let mut result = quality_from_audio(
        &audio_properties(source, &tagged, &meta),
        &tagged,
        has_lyrics,
        !meta.permissions().readonly(),
    );
    let mut track = crate::library::read_track_summary(source)?;
    if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
        track.metadata.extra = crate::library::MetadataField::ALL
            .into_iter()
            .filter_map(|field| {
                Some((
                    field.extra_key()?.to_owned(),
                    tag.get_string(field.item_key()?)?.to_owned(),
                ))
            })
            .collect();
    }
    result["tags"] = track_tags(&track, meta.len());
    result["tags"]
        .as_object_mut()
        .context("无法生成标签摘要")?
        .remove("lyrics");
    result["embeddedLyrics"] = json!(embedded);
    result["sidecarLyrics"] = json!(sidecars);
    Ok(result)
}

fn track_tags(track: &crate::library::LibraryTrack, bytes: u64) -> Value {
    let tags = &track.metadata;
    json!({"title": tags.title, "artist": tags.artist, "album": tags.album, "album_artist": tags.album_artist,
        "genre": tags.genre, "year": tags.year, "track_number": tags.track_number, "lyrics": tags.lyrics,
        "has_cover": tags.has_cover, "writable": track.writable, "extra": tags.extra,
        "duration_seconds": track.duration_seconds, "size_bytes": bytes})
}

fn read_track_tags(source: &Path) -> Result<(crate::library::LibraryTrack, u64)> {
    let meta = fs::metadata(source)?;
    if !meta.is_file() {
        bail!("音频路径必须是普通文件");
    }
    let sidecar = crate::library::sidecar_lrc_path(source);
    if let Ok(meta) = fs::metadata(sidecar)
        && (!meta.is_file() || meta.len() > JSON_LIMIT as u64)
    {
        bail!("同名 LRC 必须为 2 MiB 以内的普通文件");
    }
    Ok((crate::library::read_track(source)?, meta.len()))
}

fn compare_tags(args: &Value) -> Result<Value> {
    let source = path(args, "path")?;
    let candidate = args["candidate"]
        .as_object()
        .context("candidate 必须是字段对象")?;
    let (track, bytes) = read_track_tags(source)?;
    let current = track_tags(&track, bytes);
    let mut changed = Vec::new();
    let mut unchanged = Vec::new();
    let mut blank = Vec::new();
    let mut total_score = 0.0;
    for (field, next) in candidate {
        let value = current[field]
            .as_str()
            .or_else(|| current["extra"][field].as_str())
            .or_else(|| {
                crate::library::MetadataField::ALL
                    .iter()
                    .any(|entry| entry.extra_key() == Some(field.as_str()))
                    .then_some("")
            })
            .with_context(|| format!("未知文本标签字段：{field}"))?;
        let next_text = match next {
            Value::String(text) => std::borrow::Cow::Borrowed(text.as_str()),
            Value::Number(number) => std::borrow::Cow::Owned(number.to_string()),
            _ => bail!("标签 {field} 必须是字符串或数字"),
        };
        if value.trim().is_empty() {
            blank.push(field);
        }
        if value.trim() == next_text.trim() {
            unchanged.push(field);
            total_score += 1.0;
        } else {
            changed.push(json!({"field": field, "current": value, "next": next_text}));
            if !value.trim().is_empty() && !next_text.trim().is_empty() {
                total_score += crate::matching::similarity(value, &next_text);
            }
        }
    }
    let score = if candidate.is_empty() {
        0.0
    } else {
        total_score / candidate.len() as f64
    };
    Ok(
        json!({"path": source, "score": score, "changedFields": changed, "unchangedFields": unchanged, "blankInFile": blank}),
    )
}

fn batch_read_tags(args: &Value) -> Result<Value> {
    let paths = args["paths"].as_array().context("paths 必须是数组")?;
    let mut items = Vec::new();
    let mut bytes_left = JSON_LIMIT;
    for source in paths.iter().take(200) {
        let result = source
            .as_str()
            .filter(|source| !source.trim().is_empty() && !source.contains('\0'))
            .context("路径必须为非空字符串")
            .and_then(|source| read_track_tags(Path::new(source)));
        let item = match result {
            Ok((track, bytes)) => {
                json!({"path": source, "ok": true, "tags": track_tags(&track, bytes)})
            }
            Err(error) => json!({"path": source, "ok": false, "error": format!("{error:#}")}),
        };
        let size = serde_json::to_vec(&item)?.len() + 1;
        if size > bytes_left {
            break;
        }
        bytes_left -= size;
        items.push(item);
    }
    Ok(
        json!({"total": paths.len(), "count": items.len(), "truncated": paths.len() > items.len(), "items": items}),
    )
}

fn remove_cover(args: &Value, dry_run: bool, effects: &mut Vec<Effect>) -> Result<Value> {
    use lofty::{
        config::WriteOptions,
        file::{AudioFile, TaggedFileExt},
        picture::PictureType,
    };
    let source = path(args, "path")?;
    let has_cover = crate::library::read_cover(source)?.is_some();
    if !has_cover {
        return Ok(json!({"ok": true, "removed": false, "dryRun": dry_run}));
    }
    if dry_run {
        record(
            effects,
            Effect::other(format!("移除内嵌封面 · {}", source.display())),
        )?;
        return Ok(json!({"ok": true, "removed": true, "dryRun": true}));
    }
    let mut tagged = lofty::read_from_path(source)
        .with_context(|| format!("无法读取音频标签：{}", source.display()))?;
    let mut removed = false;
    let tag_opt = if tagged.primary_tag().is_some() {
        tagged.primary_tag_mut()
    } else {
        tagged.first_tag_mut()
    };
    if let Some(tag) = tag_opt {
        let before = tag.pictures().len();
        tag.remove_picture_type(PictureType::CoverFront);
        if tag.pictures().len() != before {
            removed = true;
        }
    }
    if removed {
        tagged
            .save_to_path(source, WriteOptions::default())
            .with_context(|| format!("保存移除封面后的音频失败：{}", source.display()))?;
    }
    Ok(json!({"ok": true, "removed": removed, "dryRun": false}))
}

fn list_library_tracks(args: &Value) -> Result<Value> {
    let db_path = crate::settings::settings_path().with_file_name("library-index.sqlite");
    if !db_path.try_exists()? {
        return Ok(json!({"total": 0, "tracks": []}));
    }
    let conn = rusqlite::Connection::open_with_flags(
        &db_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let folder = args
        .get("folder")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let ext = args
        .get("extension")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_start_matches('.')
        .to_lowercase();
    let missing_tags = optional_bool(args, "missingTags")?;
    let missing_cover = optional_bool(args, "missingCover")?;
    let missing_lyrics = optional_bool(args, "missingLyrics")?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(100)
        .clamp(1, 500) as usize;
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;

    let mut stmt = conn.prepare(
        "SELECT path, title, artist, album, duration, size, ext_lc, folder, writable, metadata
         FROM tracks ORDER BY title_key, path",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, i64>(4)?.max(0) as u64,
            row.get::<_, i64>(5)?.max(0) as u64,
            row.get::<_, String>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, i64>(8)? != 0,
            row.get::<_, String>(9)?,
        ))
    })?;

    let mut matched = Vec::new();
    let mut total = 0usize;
    for row in rows {
        let (path, title, artist, album, duration, size, ext_lc, row_folder, writable, meta_json) =
            row?;
        if !query.is_empty()
            && !title.to_lowercase().contains(&query)
            && !artist.to_lowercase().contains(&query)
            && !album.to_lowercase().contains(&query)
            && !path.to_lowercase().contains(&query)
        {
            continue;
        }
        if !folder.is_empty() && !row_folder.to_lowercase().starts_with(&folder) {
            continue;
        }
        if !ext.is_empty() && ext_lc != ext {
            continue;
        }
        let parsed: Value = serde_json::from_str(&meta_json).unwrap_or(Value::Null);
        let has_cover = parsed["has_cover"].as_bool().unwrap_or(false);
        let has_lyrics = !parsed["lyrics"].as_str().unwrap_or("").trim().is_empty();
        if missing_tags
            && !title.trim().is_empty()
            && !artist.trim().is_empty()
            && !album.trim().is_empty()
        {
            continue;
        }
        if missing_cover && has_cover {
            continue;
        }
        if missing_lyrics && has_lyrics {
            continue;
        }
        if total >= offset && matched.len() < limit {
            matched.push(json!({
                "path": path,
                "title": title,
                "artist": artist,
                "album": album,
                "durationSeconds": duration,
                "sizeBytes": size,
                "extension": ext_lc,
                "folder": row_folder,
                "writable": writable,
                "hasCover": has_cover,
                "hasLyrics": has_lyrics,
            }));
        }
        total += 1;
    }
    Ok(json!({
        "total": total,
        "offset": offset,
        "limit": limit,
        "tracks": matched,
    }))
}

pub(super) fn library_stats() -> Result<Value> {
    let db_path = crate::settings::settings_path().with_file_name("library-index.sqlite");
    let mut result = library_stats_at(&db_path)?;
    result["folders"] = json!(crate::settings::load_settings().library_folders);
    Ok(result)
}

fn library_stats_at(db_path: &Path) -> Result<Value> {
    if !db_path.try_exists()? {
        return Ok(json!({
            "total": 0, "lossless": 0, "lossy": 0,
            "missingTitle": 0, "missingArtist": 0, "missingAlbum": 0,
            "missingCover": 0, "missingLyrics": 0, "totalBytes": 0
        }));
    }
    let conn =
        rusqlite::Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut stmt =
        conn.prepare("SELECT title, artist, album, size, ext_lc, metadata FROM tracks")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?.max(0) as u64,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
        ))
    })?;
    let (mut total, mut lossless, mut missing_title, mut missing_artist, mut missing_album) =
        (0u64, 0u64, 0u64, 0u64, 0u64);
    let (mut missing_cover, mut missing_lyrics, mut total_bytes) = (0u64, 0u64, 0u64);
    for row in rows {
        let (title, artist, album, size, ext_lc, meta_json) = row?;
        total += 1;
        total_bytes = total_bytes.saturating_add(size);
        if lossless_extension(&ext_lc) {
            lossless += 1;
        }
        if title.trim().is_empty() {
            missing_title += 1;
        }
        if artist.trim().is_empty() {
            missing_artist += 1;
        }
        if album.trim().is_empty() {
            missing_album += 1;
        }
        let parsed: Value = serde_json::from_str(&meta_json).unwrap_or(Value::Null);
        if !parsed["has_cover"].as_bool().unwrap_or(false) {
            missing_cover += 1;
        }
        if parsed["lyrics"].as_str().unwrap_or("").trim().is_empty() {
            missing_lyrics += 1;
        }
    }
    Ok(json!({
        "total": total,
        "lossless": lossless,
        "lossy": total.saturating_sub(lossless),
        "missingTitle": missing_title,
        "missingArtist": missing_artist,
        "missingAlbum": missing_album,
        "missingCover": missing_cover,
        "missingLyrics": missing_lyrics,
        "totalBytes": total_bytes,
    }))
}

fn http_request(args: &Value, dry_run: bool, effects: &mut Vec<Effect>) -> Result<Value> {
    let method_str = args["method"]
        .as_str()
        .unwrap_or("GET")
        .trim()
        .to_ascii_uppercase();
    let method = match method_str.as_str() {
        "GET" => reqwest::Method::GET,
        "HEAD" => reqwest::Method::HEAD,
        "POST" => reqwest::Method::POST,
        "PUT" => reqwest::Method::PUT,
        "DELETE" => reqwest::Method::DELETE,
        other => bail!("不支持的 HTTP 方法：{other}"),
    };
    let url = reqwest::Url::parse(args["url"].as_str().context("url 必须是文本")?)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("仅支持无凭据的 HTTP/HTTPS 地址");
    }
    let opts = args.get("options").unwrap_or(&Value::Null);
    let mut headers = reqwest::header::HeaderMap::new();
    if let Some(values) = opts.get("headers").or_else(|| args.get("headers"))
        && let Some(map) = values.as_object()
    {
        for (name, value) in map {
            let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())?;
            let value = reqwest::header::HeaderValue::from_str(
                value.as_str().context("请求头必须是文本")?,
            )?;
            headers.insert(name, value);
        }
    }
    let body_bytes = if let Some(json_val) = opts.get("json") {
        headers.insert(
            reqwest::header::CONTENT_TYPE,
            reqwest::header::HeaderValue::from_static("application/json"),
        );
        Some(json_bytes(json_val)?)
    } else if let Some(raw_body) = opts.get("body") {
        match raw_body {
            Value::Null => None,
            Value::String(s) => {
                if s.len() > JSON_LIMIT {
                    bail!("HTTP 请求体超过 2 MiB 上限");
                }
                Some(s.as_bytes().to_vec())
            }
            other => {
                headers.insert(
                    reqwest::header::CONTENT_TYPE,
                    reqwest::header::HeaderValue::from_static("application/json"),
                );
                Some(json_bytes(other)?)
            }
        }
    } else {
        None
    };
    let mutating = !matches!(method, reqwest::Method::GET | reqwest::Method::HEAD);
    let follow_redirects = optional_bool(opts, "followRedirects")?;
    if dry_run && mutating {
        record(
            effects,
            Effect::other(format!(
                "HTTP {method_str} · {}（{} 字节）",
                url.origin().ascii_serialization(),
                body_bytes.as_ref().map_or(0, Vec::len)
            )),
        )?;
        return Ok(json!({
            "dryRun": true,
            "status": null,
            "ok": true,
            "headers": {},
            "url": url.as_str(),
            "text": "",
            "json": null,
        }));
    }
    let timeout = opts
        .get("timeoutSeconds")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 60);
    // Redirect policy is selected from each action's runtime options.
    let mut builder = reqwest::blocking::Client::builder()
        .pool_idle_timeout(Duration::from_secs(90))
        .pool_max_idle_per_host(8)
        .connect_timeout(Duration::from_secs(15))
        .user_agent(super::run_plan::PLAYLIST_USER_AGENT);
    if mutating || !follow_redirects && opts.get("followRedirects").is_some() {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    let client = builder.build()?;
    let mut req = client.request(method, url).headers(headers);
    if let Some(body) = body_bytes {
        req = req.body(body);
    }
    let resp = req
        .timeout(Duration::from_secs(timeout))
        .send()
        .map_err(reqwest::Error::without_url)?;
    let status = resp.status();
    let final_url = resp.url().to_string();
    let resp_headers: serde_json::Map<String, Value> = resp
        .headers()
        .iter()
        .filter_map(|(k, v)| Some((k.as_str().to_owned(), json!(v.to_str().ok()?))))
        .collect();
    let bytes = read_limited(resp)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let parsed_json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok(json!({
        "dryRun": false,
        "status": status.as_u16(),
        "ok": status.is_success(),
        "headers": resp_headers,
        "url": final_url,
        "text": text,
        "json": parsed_json,
    }))
}

fn http_download_file(args: &Value, dry_run: bool, effects: &mut Vec<Effect>) -> Result<Value> {
    const MAX_DOWNLOAD_BYTES: u64 = 20 * 1024 * 1024;
    let url = reqwest::Url::parse(args["url"].as_str().context("url 必须是文本")?)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("仅支持无凭据的 HTTP/HTTPS 地址");
    }
    let target = destination(path(args, "dst")?)?;
    let overwrite = optional_bool(args, "overwrite")?;
    check_destination(&target, overwrite)?;
    if dry_run {
        record(
            effects,
            Effect::other(format!(
                "下载文件 · {} → {}（覆盖：{overwrite}）",
                url.origin().ascii_serialization(),
                target.display()
            )),
        )?;
        return Ok(json!({"ok": true, "path": target, "bytes": 0, "dryRun": true}));
    }
    let resp = crate::http::blocking_client()
        .get(url)
        .timeout(Duration::from_secs(30))
        .header(reqwest::header::USER_AGENT, "MusicDesk-Action/2.0")
        .send()
        .map_err(reqwest::Error::without_url)?;
    if !resp.status().is_success() {
        bail!("HTTP 下载失败：状态码 {}", resp.status().as_u16());
    }
    if resp
        .content_length()
        .is_some_and(|n| n > MAX_DOWNLOAD_BYTES)
    {
        bail!("远程文件超过 20 MiB 限制");
    }
    let mut buf = Vec::new();
    resp.take(MAX_DOWNLOAD_BYTES + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_DOWNLOAD_BYTES {
        bail!("远程文件超过 20 MiB 限制");
    }
    let len = buf.len();
    stage_file(&target, overwrite, |output| {
        output.write_all(&buf)?;
        Ok(())
    })?;
    Ok(json!({"ok": true, "path": target, "bytes": len, "dryRun": false}))
}

fn app_get_settings() -> Result<Value> {
    let settings = crate::settings::load_settings();
    let fields: Vec<String> = crate::library::MetadataField::LABELS
        .into_iter()
        .zip(settings.match_fields)
        .filter(|&(_, on)| on)
        .map(|(label, _)| label.to_owned())
        .collect();
    Ok(json!({
        "downloadDir": settings.download_directory,
        "downloadConcurrency": settings.download_concurrency,
        "downloadConnections": settings.download_connections,
        "matchConcurrency": settings.match_concurrency,
        "downloadSources": {
            "netease": settings.download_sources.enabled(0),
            "qq": settings.download_sources.enabled(1),
            "kugou": settings.download_sources.enabled(2),
        },
        "overwriteExistingTags": settings.overwrite_existing_tags,
        "embedLyrics": settings.embed_lyrics,
        "saveSidecarLrc": settings.save_sidecar_lrc,
        "lyricPreferWord": settings.lyric_prefer_word,
        "lyricTranslation": settings.lyric_translation,
        "lyricRomanization": settings.lyric_romanization,
        "enabledMatchFields": fields,
        "libraryFolders": settings.library_folders,
    }))
}

fn app_list_plugins() -> Result<Value> {
    let catalog = crate::plugins::summaries();
    let list: Vec<Value> = catalog
        .plugins
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "version": p.version,
                "packageId": p.package_id,
                "packageName": p.package_name,
                "enabled": p.enabled,
                "capabilities": p.capabilities,
                "disabledCapabilities": p.disabled_capabilities,
                "lastError": p.last_error,
            })
        })
        .collect();
    Ok(json!({
        "plugins": list,
        "sourceOrders": catalog.source_orders,
        "disabledSources": catalog.disabled_sources,
    }))
}

fn app_qualities_for(args: &Value) -> Result<Value> {
    let platform = args["platform"]
        .as_str()
        .unwrap_or("netease")
        .trim()
        .to_ascii_lowercase();
    let list: Vec<Value> = crate::domain::qualities_for(&platform)
        .iter()
        .map(|q| {
            json!({
                "id": q.id,
                "label": q.label,
                "detail": q.detail,
                "isEffect": matches!(q.id.as_ref(), "jyeffect" | "sky"),
            })
        })
        .collect();
    Ok(json!(list))
}

fn list_sources(args: &Value) -> Result<Value> {
    source_snapshot(args, false)
}

pub(super) fn source_snapshot(args: &Value, include_plugins: bool) -> Result<Value> {
    use crate::{plugins, tag_sources};
    const CAPABILITIES: [&str; 4] = ["musicUrl", "searchSongs", "getLyrics", "searchCovers"];
    let capability = args
        .get("capability")
        .filter(|value| !value.is_null())
        .map(|value| {
            value
                .as_str()
                .filter(|capability| CAPABILITIES.contains(capability))
                .context("capability 必须是 musicUrl、searchSongs、getLyrics 或 searchCovers")
        })
        .transpose()?;
    let catalog = plugins::summaries();
    let settings = crate::settings::load_settings();
    let mut source_groups = serde_json::Map::new();
    for cap in CAPABILITIES
        .into_iter()
        .filter(|cap| capability.is_none_or(|filter| *cap == filter))
    {
        let builtins: Vec<_> = match cap {
            "musicUrl" => Vec::new(),
            "getLyrics" => settings
                .lyric_sources
                .order()
                .iter()
                .copied()
                .filter(|index| *index != 7)
                .collect(),
            "searchCovers" => settings
                .tag_sources
                .order()
                .iter()
                .copied()
                .filter(|index| [0, 1, 2, 4, 5, 6, 7, 8].contains(index))
                .collect(),
            _ => settings.tag_sources.order().to_vec(),
        };
        let order = plugins::source_order(cap, &builtins);
        let entries: Vec<_> = order.iter().enumerate().filter_map(|(index, key)| {
            let priority = index + 1;
            if let Some(builtin) = key.strip_prefix("builtin:").and_then(|index| index.parse::<usize>().ok()) {
                let enabled = match cap {
                    "getLyrics" => settings.lyric_sources.enabled(builtin),
                    "searchCovers" => !catalog.disabled_sources.contains(&format!("searchCovers:{key}")),
                    _ => settings.tag_sources.enabled(builtin),
                };
                return Some(json!({"id": key, "name": tag_sources::SOURCES.get(builtin)?,
                    "enabled": enabled, "platform": tag_sources::PLATFORMS.get(builtin)?, "priority": priority, "builtin": true}));
            }
            let parts = plugins::split_sub_source_key(key);
            let id = parts.map_or(key.as_str(), |(id, _)| id);
            let plugin = catalog.plugins.iter().find(|plugin| plugin.id == id)?;
            if let Some((_, code)) = parts {
                let source = plugin.declared_sub_sources().into_iter().find(|source| source.code == code)?;
                Some(json!({"id": key, "name": format!("{} · {}", plugin.display_name(), source.label), "pluginId": id,
                    "enabled": source.enabled, "platform": source.platform, "code": code, "priority": priority, "builtin": false}))
            } else {
                Some(json!({"id": key, "name": plugin.display_name(), "pluginId": id,
                    "enabled": plugin.supports(cap), "platform": null, "priority": priority, "builtin": false}))
            }
        }).collect();
        source_groups.insert(cap.to_owned(), json!(entries));
    }
    let mut result = json!({"capabilities": source_groups});
    if include_plugins {
        let plugin_rows: Vec<_> = catalog.plugins.iter()
            .filter(|plugin| capability.is_none_or(|cap| plugin.capabilities.iter().any(|value| value == cap)))
            .map(|plugin| {
                let subs: Vec<_> = plugin.declared_sub_sources().into_iter().map(|source| json!({
                    "id": plugins::sub_source_key(&plugin.id, &source.code), "code": source.code,
                    "platform": source.platform, "name": source.label, "enabled": source.enabled,
                })).collect();
                json!({"id": plugin.id, "name": plugin.display_name(), "version": plugin.version,
                    "enabled": plugin.enabled, "capabilities": plugin.capabilities, "disabledCapabilities": plugin.disabled_capabilities,
                    "subSources": subs, "hasUpdateError": plugin.last_error.is_some()})
            }).collect();
        let warnings: Vec<_> = plugins::unhealthy_plugins(3).into_iter().filter(|warning| {
            plugin_rows.iter().any(|plugin| plugin["id"] == warning.plugin_id.as_str())
        }).map(|warning| json!({"id": warning.health_key, "pluginId": warning.plugin_id,
            "subSourceCode": warning.sub_source_code, "consecutiveFailures": warning.consecutive_failures})).collect();
        result["plugins"] = json!(plugin_rows);
        result["healthWarnings"] = json!(warnings);
    }
    Ok(result)
}

fn parse_filename(args: &Value) -> Result<Value> {
    let input = path(args, "path")?
        .to_str()
        .context("文件名必须是 UTF-8 文本")?;
    let file = Path::new(input.rsplit(['/', '\\']).next().unwrap_or_default());
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .context("缺少文件名")?;
    let ext = extension(file);
    let (stem, ext) = if !ext.is_empty()
        && ext.len() <= 12
        && ext.bytes().all(|byte| byte.is_ascii_alphanumeric())
    {
        (
            file.file_stem()
                .and_then(|name| name.to_str())
                .context("缺少文件名主体")?,
            ext,
        )
    } else {
        (name, String::new())
    };
    let (mut remainder, mut track, mut disc) = (stem.trim(), None::<u32>, None::<u32>);
    let leading_digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let first_length = leading_digits(remainder);
    if (1..=3).contains(&first_length) {
        let (first, tail) = remainder.split_at(first_length);
        if let Some(second) = tail.strip_prefix(['-', '.']) {
            let second_length = leading_digits(second);
            if (1..=3).contains(&second_length) {
                let (number, rest) = second.split_at(second_length);
                if let Some(title) = filename_number_suffix(rest) {
                    disc = first.parse().ok();
                    track = number.parse().ok();
                    remainder = title;
                }
            }
        }
        if track.is_none()
            && let Some(title) = filename_number_suffix(tail)
        {
            track = first.parse().ok();
            remainder = title;
        }
    }
    let (artist, title) = remainder
        .split_once(" - ")
        .map_or(("", remainder), |(left, right)| (left.trim(), right.trim()));
    Ok(
        json!({"fileName": name, "stem": stem, "ext": ext, "trackNumber": track,
        "discNumber": disc, "artist": artist, "title": title}),
    )
}

fn filename_number_suffix(text: &str) -> Option<&str> {
    let separator = text.chars().next()?;
    if !separator.is_whitespace() && !matches!(separator, '.' | '-' | '_' | ')') {
        return None;
    }
    let title = text.trim_start_matches(|character: char| {
        character.is_whitespace() || matches!(character, '.' | '-' | '_' | ')')
    });
    (!title.is_empty()).then_some(title)
}

fn normalize_text(args: &Value) -> Result<Value> {
    let text = args["text"].as_str().context("text 必须为字符串")?;
    let result = match args["mode"].as_str().unwrap_or("trim_collapse") {
        "trim_collapse" => text.split_whitespace().collect::<Vec<_>>().join(" "),
        "lower" => text.to_lowercase(),
        "upper" => text.to_uppercase(),
        "fullwidth_to_halfwidth" => text
            .chars()
            .map(|character| match character {
                '\u{3000}' => ' ',
                '\u{ff01}'..='\u{ff5e}' => {
                    char::from_u32(character as u32 - 0xfee0).unwrap_or(character)
                }
                _ => character,
            })
            .collect(),
        "strip_brackets" => {
            let mut remaining = text.trim();
            while let Some(close) = remaining.chars().next_back() {
                let open = match close {
                    ')' => '(',
                    ']' => '[',
                    '）' => '（',
                    '】' => '【',
                    '］' => '［',
                    _ => break,
                };
                let mut depth = 0usize;
                let opening = remaining
                    .char_indices()
                    .rev()
                    .find_map(|(index, character)| {
                        if character == close {
                            depth += 1;
                        }
                        if character == open {
                            depth -= 1;
                            if depth == 0 {
                                return Some(index);
                            }
                        }
                        None
                    });
                let Some(index) = opening.filter(|index| *index > 0) else {
                    break;
                };
                remaining = remaining[..index].trim_end();
            }
            remaining.to_owned()
        }
        _ => bail!("未知的 normalizeText mode"),
    };
    Ok(json!(result))
}

fn format_duration(args: &Value) -> Result<Value> {
    let value = args["value"]
        .as_f64()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .context("value 必须是非负数")?;
    let ms = if optional_bool(args, "isMs")? {
        value
    } else {
        value * 1000.0
    }
    .round();
    if ms >= u64::MAX as f64 {
        bail!("时长超出范围");
    }
    let ms = ms as u64;
    let whole = ms / 1000;
    let text = if whole >= 3600 {
        format!(
            "{:02}:{:02}:{:02}",
            whole / 3600,
            whole / 60 % 60,
            whole % 60
        )
    } else {
        format!("{:02}:{:02}", whole / 60, whole % 60)
    };
    Ok(json!({"seconds": ms as f64 / 1000.0, "ms": ms, "text": text}))
}

fn duration_ms(text: &str) -> Option<u64> {
    let (whole, fraction) = text
        .trim()
        .split_once('.')
        .map_or((text.trim(), ""), |(whole, fraction)| (whole, fraction));
    if text.contains('.') && (fraction.is_empty() || fraction.len() > 3) {
        return None;
    }
    let parse = |digits: &str| {
        (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| digits.parse::<u64>().ok())
            .flatten()
    };
    let mut parts = whole.rsplit(':');
    let seconds = parse(parts.next()?).filter(|value| *value < 60)?;
    let minutes = parse(parts.next()?)?;
    let hours = parts.next().map(parse);
    if parts.next().is_some() || hours.is_some() && minutes >= 60 {
        return None;
    }
    let hours = match hours {
        Some(value) => value?,
        None => 0,
    };
    let whole = hours
        .checked_mul(3600)?
        .checked_add(minutes.checked_mul(60)?)?
        .checked_add(seconds)?;
    let fractional_ms = if fraction.is_empty() {
        0
    } else {
        parse(fraction)? * 10u64.pow(3 - fraction.len() as u32)
    };
    whole.checked_mul(1000)?.checked_add(fractional_ms)
}

fn parse_duration(args: &Value) -> Result<Value> {
    let text = args["text"].as_str().context("text 必须为字符串")?;
    let ms = duration_ms(text);
    Ok(json!({"ok": ms.is_some(), "seconds": ms.map(|ms| ms as f64 / 1000.0), "ms": ms}))
}

fn regex_operation(operation: &str, args: &Value) -> Result<Value> {
    const LIMIT: usize = 256 * 1024;
    let text = args["text"].as_str().context("text 必须是字符串")?;
    let pattern = args["pattern"].as_str().context("pattern 必须是字符串")?;
    let replace = operation == "utils.regexReplace";
    let replacement = if replace {
        args["replacement"]
            .as_str()
            .context("replacement 必须是字符串")?
    } else {
        ""
    };
    if [text, pattern, replacement]
        .iter()
        .any(|value| value.len() > LIMIT)
    {
        bail!("正则输入各项不得超过 256 KiB");
    }
    let all = optional_bool(args, if replace { "all" } else { "global" })?;
    let insensitive = optional_bool(args, "caseInsensitive")?;
    let runtime = rquickjs::Runtime::new()?;
    runtime.set_memory_limit(16 * 1024 * 1024);
    runtime.set_max_stack_size(256 * 1024);
    let started = std::time::Instant::now();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        started.elapsed() >= Duration::from_millis(100)
    })));
    let context = rquickjs::Context::full(&runtime)?;
    let output = context.with(|ctx| -> Result<String> {
        use rquickjs::CatchResultExt;
        let globals = ctx.globals();
        globals.set("text", text)?;
        globals.set("pattern", pattern)?;
        globals.set("replacement", replacement)?;
        globals.set("replace", replace)?;
        globals.set("all", all)?;
        globals.set("flags", if insensitive { "giu" } else { "gu" })?;
        ctx.eval::<String, _>(r#"
            (() => {
                const expression = new RegExp(pattern, flags);
                const matches = [];
                let groups = [], output = '', end = 0, count = 0, matchText = null;
                for (const match of text.matchAll(expression)) {
                    if (++count > 5000) throw new RangeError('正则最多返回或替换 5000 项');
                    if (replace) {
                        const value = replacement.replace(/\$\$|\$\{([^}]+)\}|\$([a-zA-Z_0-9]+)/g,
                            (token, braced, plain) => {
                                if (token === '$$') return '$';
                                const key = braced ?? plain;
                                return (/^[0-9]+$/.test(key) ? match[key] : match.groups?.[key]) ?? '';
                            });
                        output += text.slice(end, match.index) + value;
                        end = match.index + match[0].length;
                        if (output.length > 262144) throw new RangeError('正则替换结果过长');
                    } else {
                        if (count === 1) { matchText = match[0]; groups = match.slice(1); }
                        matches.push(match[0]);
                    }
                    if (!all) break;
                }
                return JSON.stringify(replace ? {text: output + text.slice(end), replacements: count}
                    : {matched: count > 0, matchText, groups, matches});
            })()
        "#).catch(&ctx).map_err(|error| anyhow::anyhow!("正则执行失败：{error}"))
    })?;
    if output.len() > JSON_LIMIT {
        bail!("正则结果超过 2 MiB");
    }
    Ok(serde_json::from_str(&output)?)
}

pub(super) fn lyrics_quality(text: &str) -> Value {
    use crate::lyrics::Document;
    if text.len() > JSON_LIMIT {
        return json!({"ok": false, "issues": ["歌词超过 2 MiB"]});
    }
    let text = text.trim_start_matches('\u{feff}');
    let document = Document::parse(text);
    let mut issues = Vec::new();
    if let Err(error) = crate::lyrics::validate_source(text) {
        issues.push(error.to_string());
    }
    let (mut timed, mut words, mut translated, mut romanized) = (0, 0, 0, 0);
    let mut previous_time = None;
    for (index, line) in document.lines.iter().enumerate() {
        if let Some(time) = line.time_ms {
            timed += 1;
            if document.original_ttml.is_none()
                && previous_time.is_some_and(|previous| time < previous)
                && issues.len() < 32
            {
                issues.push(format!("第 {} 行时间早于上一行", index + 1));
            }
            previous_time = Some(time);
            if line.end_ms.is_some_and(|end| end < time) && issues.len() < 32 {
                issues.push(format!("第 {} 行结束时间早于起始时间", index + 1));
            }
        }
        words += line.words.len();
        if (line.words.iter().any(|word| word.end < word.start)
            || (document.original_ttml.is_none()
                && line
                    .words
                    .windows(2)
                    .any(|pair| pair[1].start < pair[0].start)))
            && issues.len() < 32
        {
            issues.push(format!("第 {} 行逐字时间顺序有误", index + 1));
        }
        translated += usize::from(!line.translation.trim().is_empty());
        romanized += usize::from(!line.romanization.trim().is_empty());
    }
    let format = if document.original_ttml.is_some() || text.trim_start().starts_with("<tt") {
        "ttml"
    } else if text.contains("-->") || text.lines().any(|line| line.starts_with("Dialogue:")) {
        "subtitle"
    } else if text.contains("LyricContent=")
        || text.lines().any(|line| {
            line.strip_prefix('[')
                .and_then(|rest| rest.split_once(']'))
                .is_some_and(|(time, _)| {
                    time.split_once(',').is_some_and(|(start, duration)| {
                        start.parse::<u64>().is_ok() && duration.parse::<u64>().is_ok()
                    })
                })
        })
    {
        "qrc"
    } else if text
        .lines()
        .any(|line| line.contains('<') && line.contains('>'))
        && words > 0
    {
        "elrc"
    } else if words > 0 {
        "spl"
    } else if timed > 0 {
        "lrc"
    } else {
        "plain"
    };
    let lines = document.lines.len();
    let coverage = |count| {
        if lines > 0 {
            count as f64 / lines as f64
        } else {
            0.0
        }
    };
    json!({"ok": issues.is_empty(), "format": format, "lineCount": lines, "timedLineCount": timed,
        "wordCount": words, "wordSynced": document.word_sync, "translationCount": translated,
        "romanizationCount": romanized, "translationCoverage": coverage(translated),
        "romanizationCoverage": coverage(romanized), "issues": issues})
}

#[cfg(test)]
pub(super) fn write_test_wav(path: &Path) {
    let mut audio = b"RIFF".to_vec();
    audio.extend_from_slice(&196u32.to_le_bytes());
    audio.extend_from_slice(
        b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\xa0\0\0\0",
    );
    audio.extend_from_slice(&[0; 160]);
    fs::write(path, audio).unwrap();
}

#[cfg(test)]
mod tests {
    use super::{Effect, JSON_LIMIT, Policy, dispatch};
    use serde_json::{Value, json};
    use std::{fs, path::PathBuf};

    struct Fixture(PathBuf);

    impl Fixture {
        fn create() -> Self {
            let path =
                std::env::temp_dir().join(format!("musicdesk-host-{}", super::super::new_id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn call(
        operation: &str,
        args: Value,
        dry_run: bool,
        capability: &str,
        effects: &mut Vec<Effect>,
    ) -> anyhow::Result<Value> {
        dispatch(
            operation,
            &args,
            dry_run,
            &Policy {
                capabilities: vec![capability.into()],
                ..Default::default()
            },
            effects,
        )
        .unwrap()
    }

    #[test]
    fn transfer_preview_accepts_missing_directories_without_creating_them() {
        let fixture = Fixture::create();
        let source = fixture.0.join("source.mp3");
        let target = fixture.0.join("新歌手/新专辑/结果.mp3");
        fs::write(&source, b"audio").unwrap();
        let mut effects = Vec::new();
        let args = json!({"src":source,"dst":target});
        for operation in ["fs.copyFile", "fs.moveFile"] {
            assert_eq!(
                call(operation, args.clone(), true, "fs_write", &mut effects).unwrap()["dryRun"],
                true
            );
            assert!(source.is_file());
            assert!(!fixture.0.join("新歌手").exists());
        }
        assert_eq!(effects.len(), 2);
        assert!(call("fs.moveFile", args.clone(), false, "fs_write", &mut effects).is_err());
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        call("fs.moveFile", args, false, "fs_write", &mut effects).unwrap();
        assert_eq!(fs::read(target).unwrap(), b"audio");
        assert!(!source.exists());
    }

    #[test]
    fn csv_preserves_quoted_cells_and_checks_preview_permissions_and_overwrite() {
        let fixture = Fixture::create();
        let path = fixture.0.join("table.csv");
        let mut effects = Vec::new();
        let input = json!({"path":path,"delimiter":";","headers":["title","artist"],"rows":[
            {"title":"音;乐\r\n\"Live\"","artist":"A","_extra":["note"]},
            ["Next","B"]
        ]});
        assert!(call("fs.writeCsv", input.clone(), true, "fs_read", &mut effects).is_err());
        let preview = call("fs.writeCsv", input.clone(), true, "fs_write", &mut effects).unwrap();
        assert_eq!(preview["rows"], 2);
        assert_eq!(preview["dryRun"], true);
        assert_eq!(effects.len(), 1);
        assert!(!path.exists());
        let written = call(
            "fs.writeCsv",
            input.clone(),
            false,
            "fs_write",
            &mut effects,
        )
        .unwrap();
        let contents = fs::read(&path).unwrap();
        assert_eq!(written["bytes"], contents.len());
        assert!(
            call(
                "fs.writeCsv",
                input.clone(),
                false,
                "fs_write",
                &mut effects
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), contents);
        let mut with_bom = b"\xef\xbb\xbf".to_vec();
        with_bom.extend_from_slice(&contents);
        fs::write(&path, with_bom).unwrap();
        let read = call(
            "fs.readCsv",
            json!({"path":path,"delimiter":";","limit":1}),
            false,
            "fs_read",
            &mut effects,
        )
        .unwrap();
        assert_eq!(read["headers"], json!(["title", "artist"]));
        assert_eq!(read["rows"][0], input["rows"][0]);
        assert_eq!(read["totalRows"], 2);
        assert_eq!(read["truncated"], true);
        let no_header = call(
            "fs.readCsv",
            json!({"path":path,"delimiter":";","hasHeader":false}),
            true,
            "fs_read",
            &mut effects,
        )
        .unwrap();
        assert_eq!(no_header["headers"], json!([]));
        assert_eq!(
            no_header["rows"][1],
            json!(["音;乐\r\n\"Live\"", "A", "note"])
        );
        fs::write(&path, b"name\n\"unterminated").unwrap();
        assert!(
            call(
                "fs.readCsv",
                json!({"path":path}),
                false,
                "fs_read",
                &mut effects
            )
            .is_err()
        );
    }

    #[test]
    fn folder_stats_and_duplicates_distinguish_same_size_from_same_content() {
        let fixture = Fixture::create();
        let nested = fixture.0.join("nested");
        fs::create_dir(&nested).unwrap();
        fs::write(fixture.0.join("same.FLAC"), b"abc").unwrap();
        fs::write(nested.join("other.flac"), b"abc").unwrap();
        fs::write(nested.join("same.flac"), b"xyz").unwrap();
        fs::write(nested.join("notes"), b"abc").unwrap();
        let mut effects = Vec::new();
        let stats = call(
            "fs.dirStats",
            json!({"dir":fixture.0}),
            true,
            "fs_scan",
            &mut effects,
        )
        .unwrap();
        assert_eq!(stats["fileCount"], 4);
        assert_eq!(stats["dirCount"], 1);
        assert_eq!(stats["audioCount"], 3);
        assert_eq!(stats["totalBytes"], 12);
        assert_eq!(stats["extensions"], json!({"flac":3,"":1}));
        let shallow = call(
            "fs.dirStats",
            json!({"dir":fixture.0,"recursive":false}),
            true,
            "fs_scan",
            &mut effects,
        )
        .unwrap();
        assert_eq!(shallow["fileCount"], 1);
        let duplicates = |mode, limit| {
            call(
                "fs.findDuplicates",
                json!({"dir":fixture.0,"mode":mode,"limitFiles":limit,"extensions":[".FLAC"]}),
                true,
                "fs_read",
                &mut Vec::new(),
            )
            .unwrap()
        };
        let hash = duplicates("hash", 2000);
        assert_eq!(hash["scannedFiles"], 4);
        assert_eq!(hash["groupCount"], 1);
        assert_eq!(hash["wastedBytes"], 3);
        assert_eq!(
            hash["groups"][0]["key"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            duplicates("name_size", 2000)["groups"][0]["key"],
            "same.flac:3"
        );
        assert_eq!(duplicates("hash", 1)["truncated"], true);
    }

    #[test]
    fn quality_compares_tags_and_batch_returns_per_file_errors() {
        let fixture = Fixture::create();
        let path = fixture.0.join("untagged.wav");
        super::write_test_wav(&path);
        fs::write(path.with_extension("lrc"), "[00:01.00]Hello").unwrap();
        let mut effects = Vec::new();
        let quality = call(
            "library.inspectQuality",
            json!({"path":path}),
            true,
            "tags_read",
            &mut effects,
        )
        .unwrap();
        assert_eq!(quality["tier"], "lossless");
        assert_eq!(quality["channels"], 1);
        assert_eq!(quality["sampleRateHz"], 8000);
        assert_eq!(quality["bitDepth"], 16);
        assert_eq!(quality["hasLyrics"], true);
        assert_eq!(quality["hasCover"], false);
        assert_eq!(
            quality["missingCoreFields"],
            json!(["title", "artist", "album"])
        );
        let comparison = call(
            "library.compareTags",
            json!({"path":path,"candidate":{"title":"New","artist":""}}),
            false,
            "tags_read",
            &mut effects,
        )
        .unwrap();
        assert_eq!(comparison["score"], 0.5);
        assert_eq!(
            comparison["changedFields"],
            json!([{"field":"title","current":"","next":"New"}])
        );
        assert_eq!(comparison["unchangedFields"], json!(["artist"]));
        assert_eq!(comparison["blankInFile"].as_array().unwrap().len(), 2);
        let mut paths = vec![json!(fixture.0.join("missing.wav")); 201];
        paths[0] = json!(path);
        let batch = call(
            "library.batchReadTags",
            json!({"paths":paths}),
            false,
            "tags_read",
            &mut effects,
        )
        .unwrap();
        assert_eq!(batch["total"], 201);
        assert_eq!(batch["count"], 200);
        assert_eq!(batch["truncated"], true);
        assert_eq!(batch["items"][0]["ok"], true);
        assert_eq!(batch["items"][1]["ok"], false);
    }

    #[test]
    fn library_stats_aggregates_in_database_and_handles_missing_index() {
        let fixture = Fixture::create();
        let path = fixture.0.join("index.sqlite3");
        assert_eq!(super::library_stats_at(&path).unwrap()["total"], 0);
        let database = rusqlite::Connection::open(&path).unwrap();
        database.execute_batch(r#"CREATE TABLE tracks(title, artist, album, size, ext_lc, metadata);
            INSERT INTO tracks VALUES ('Song','Artist','Album',100,'flac','{"has_cover":true,"lyrics":"words"}');
            INSERT INTO tracks VALUES ('','',' ',50,'mp3','{}');"#).unwrap();
        let stats = super::library_stats_at(&path).unwrap();
        assert_eq!(
            stats,
            json!({"total":2,"lossless":1,"lossy":1,"missingTitle":1,"missingArtist":1,
            "missingAlbum":1,"missingCover":1,"missingLyrics":1,"totalBytes":150})
        );
    }

    #[test]
    fn text_utilities_handle_unicode_tracks_captures_and_duration_bounds() {
        let tool = |name, args| call(name, args, false, "", &mut Vec::new()).unwrap();
        let filename = tool(
            "utils.parseFilename",
            json!({"path":r"C:\audio\2-01. 歌手 - 曲.FLAC"}),
        );
        assert_eq!(filename["artist"], "歌手");
        assert_eq!(filename["title"], "曲");
        assert_eq!(filename["ext"], "flac");
        assert_eq!(filename["discNumber"], 2);
        assert_eq!(filename["trackNumber"], 1);
        assert_eq!(
            tool("utils.parseFilename", json!({"path":"01 - Song"}))["title"],
            "Song"
        );
        assert_eq!(
            tool("utils.parseFilename", json!({"path":"Artist - Song.mp3"}))["artist"],
            "Artist"
        );
        assert_eq!(
            tool(
                "utils.normalizeText",
                json!({"text":"曲 (Live) [2026]（现场）", "mode":"strip_brackets"})
            ),
            "曲"
        );
        assert_eq!(
            tool(
                "utils.normalizeText",
                json!({"text":"Ａ　１２", "mode":"fullwidth_to_halfwidth"})
            ),
            "A 12"
        );
        assert_eq!(
            tool("utils.normalizeText", json!({"text":" \t甲 乙\n丙  "})),
            "甲 乙 丙"
        );
        let matched = tool(
            "utils.regexMatch",
            json!({"text":"A1 a2", "pattern":"(a)([0-9])", "global":true, "caseInsensitive":true}),
        );
        assert_eq!(
            matched,
            json!({"matched":true,"matchText":"A1","groups":["A","1"],"matches":["A1","a2"]})
        );
        assert_eq!(
            tool(
                "utils.regexReplace",
                json!({"text":"甲1 甲2","pattern":"甲(?<number>[0-9])","replacement":"${number}号$$","all":true})
            ),
            json!({"text":"1号$ 2号$","replacements":2})
        );
        assert!(
            call(
                "utils.regexMatch",
                json!({"text":"text","pattern":"("}),
                false,
                "",
                &mut Vec::new()
            )
            .is_err()
        );
        assert_eq!(
            tool("utils.parseDuration", json!({"text":"03:45.120"}))["ms"],
            225_120
        );
        assert_eq!(
            tool("utils.parseDuration", json!({"text":"1:02:03"}))["ms"],
            3_723_000
        );
        assert_eq!(
            tool("utils.parseDuration", json!({"text":"01:60"}))["ok"],
            false
        );
        assert_eq!(
            tool("utils.formatDuration", json!({"value":225_120,"isMs":true}))["text"],
            "03:45"
        );
        assert_eq!(
            tool("utils.formatDuration", json!({"value":3723}))["text"],
            "01:02:03"
        );
        let now = tool("utils.now", json!({}));
        assert_eq!(
            now["unixMs"].as_i64().unwrap() / 1000,
            now["unixSeconds"].as_i64().unwrap()
        );
        assert!(chrono::DateTime::parse_from_rfc3339(now["iso8601"].as_str().unwrap()).is_ok());
    }

    #[test]
    fn list_dir_controls_recursion_and_requires_capability() {
        let fixture = Fixture::create();
        fs::create_dir(fixture.0.join("sub")).unwrap();
        fs::write(fixture.0.join("sub/song.txt"), "song").unwrap();
        let shallow = call(
            "fs.listDir",
            json!({"dir": fixture.0}),
            true,
            "fs_scan",
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(shallow.as_array().unwrap().len(), 1);
        assert_eq!(shallow[0]["kind"], "directory");
        let deep = call(
            "fs.listDir",
            json!({"dir": fixture.0, "recursive": true}),
            true,
            "fs_scan",
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(deep.as_array().unwrap().len(), 2);
        assert!(
            deep.as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["name"] == "song.txt" && entry["size_bytes"] == 4)
        );
        assert!(
            call(
                "fs.listDir",
                json!({"dir": fixture.0}),
                true,
                "fs_read",
                &mut Vec::new()
            )
            .is_err()
        );
    }

    #[test]
    fn json_io_roundtrips_with_limits_dry_run_and_no_overwrite() {
        let fixture = Fixture::create();
        let path = fixture.0.join("test.json");
        let payload = json!({"曲目": ["Demo", 4]});
        let params = json!({"path":path, "data":payload});
        let mut effects = Vec::new();
        call(
            "fs.writeJson",
            params.clone(),
            true,
            "fs_write",
            &mut effects,
        )
        .unwrap();
        assert!(!path.exists());
        assert!(effects[0].detail.contains("test.json"));
        call(
            "fs.writeJson",
            params.clone(),
            false,
            "fs_write",
            &mut effects,
        )
        .unwrap();
        assert!(call("fs.writeJson", params, false, "fs_write", &mut effects).is_err());
        assert_eq!(
            call(
                "fs.readJson",
                json!({"path": path}),
                true,
                "fs_read",
                &mut effects
            )
            .unwrap(),
            payload
        );
        let huge = "a".repeat(JSON_LIMIT + 1);
        assert!(
            call(
                "fs.writeJson",
                json!({"path":path, "data":huge, "overwrite":true}),
                true,
                "fs_write",
                &mut effects
            )
            .is_err()
        );
        fs::write(&path, huge).unwrap();
        assert!(
            call(
                "fs.readJson",
                json!({"path":path}),
                true,
                "fs_read",
                &mut effects
            )
            .is_err()
        );
    }

    #[test]
    fn copy_and_move_preserve_targets_by_default() {
        let fixture = Fixture::create();
        let source = fixture.0.join("source.txt");
        let copied = fixture.0.join("copied.txt");
        let moved = fixture.0.join("moved.txt");
        let mut effects = Vec::new();
        fs::write(&source, "audio").unwrap();
        for (operation, destination, capability) in [
            ("fs.copyFile", &copied, "copy"),
            ("fs.moveFile", &moved, "move"),
        ] {
            let params = json!({"src":source,"dst":destination});
            call(operation, params.clone(), true, capability, &mut effects).unwrap();
            assert!(source.exists() && !destination.exists());
            fs::write(destination, "keep").unwrap();
            assert!(call(operation, params, false, capability, &mut effects).is_err());
            assert_eq!(fs::read_to_string(destination).unwrap(), "keep");
            call(
                operation,
                json!({"src":source,"dst":destination,"overwrite":true}),
                false,
                capability,
                &mut effects,
            )
            .unwrap();
            assert_eq!(fs::read_to_string(destination).unwrap(), "audio");
        }
        assert!(!source.exists());
    }

    #[test]
    fn post_preview_never_contacts_server() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let result = call("http.postJson", json!({"url":format!("http://{}/sample", listener.local_addr().unwrap()),"body":{"x":1}}), true, "http", &mut Vec::new()).unwrap();
        assert_eq!(result["dryRun"], true);
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert!(
            call(
                "http.postJson",
                json!({"url":"file:///ignored","body":null}),
                true,
                "http",
                &mut Vec::new()
            )
            .is_err()
        );
    }

    #[test]
    fn process_preview_binds_the_exact_command_and_denies_unapproved_execution() {
        let fixture = Fixture::create();
        let program = std::env::current_exe().unwrap();
        let args = json!({"program":program,"args":["original"],"options":{"working_dir":fixture.0,"timeout_seconds":300}});
        let mut effects = Vec::new();
        assert!(
            call(
                "process.run",
                args.clone(),
                false,
                "run_program",
                &mut effects
            )
            .is_err()
        );
        let result = call(
            "process.run",
            args.clone(),
            true,
            "run_program",
            &mut effects,
        )
        .unwrap();
        assert_eq!(result["dryRun"], true);
        assert!(result["exit_code"].is_null());
        assert_eq!(effects.len(), 1);
        let policy = Policy {
            capabilities: vec!["run_program".into()],
            approved_programs: vec![effects[0].program.clone().unwrap()],
        };
        let mut invalid = args.clone();
        invalid["options"]["timeout_seconds"] = json!(301);
        assert!(
            dispatch("process.run", &invalid, true, &policy, &mut Vec::new())
                .unwrap()
                .is_err()
        );
        let mut changed = args;
        changed["args"][0] = json!("different");
        let error = dispatch("process.run", &changed, false, &policy, &mut Vec::new())
            .unwrap()
            .unwrap_err();
        assert!(error.to_string().contains("授权预览不符"));
    }

    #[test]
    fn extended_fs_app_and_utils_host_apis_respect_dry_run_and_limits() {
        let fixture = Fixture::create();
        let file = fixture.0.join("songs.txt");
        let mut effects = Vec::new();
        call(
            "fs.appendText",
            json!({"path": file, "content": "Pieces - Sum 41\n\nStill Waiting - Sum 41\n"}),
            true,
            "fs_write",
            &mut effects,
        )
        .unwrap();
        assert!(!file.exists());
        call(
            "fs.appendText",
            json!({"path": file, "content": "Pieces - Sum 41\n\nStill Waiting - Sum 41\n"}),
            false,
            "fs_write",
            &mut effects,
        )
        .unwrap();
        let lines = call(
            "fs.readLines",
            json!({"path": file, "skipEmpty": true}),
            false,
            "fs_read",
            &mut effects,
        )
        .unwrap();
        assert_eq!(lines, json!(["Pieces - Sum 41", "Still Waiting - Sum 41"]));
        let hash = call(
            "fs.fileHash",
            json!({"path": file}),
            false,
            "fs_read",
            &mut effects,
        )
        .unwrap();
        assert_eq!(hash["algorithm"], "sha256");
        assert_eq!(hash["hash"].as_str().unwrap().len(), 64);

        call(
            "fs.deleteFile",
            json!({"path": file}),
            true,
            "fs_write",
            &mut effects,
        )
        .unwrap();
        assert!(file.exists());
        call(
            "fs.deleteFile",
            json!({"path": file}),
            false,
            "fs_write",
            &mut effects,
        )
        .unwrap();
        assert!(!file.exists());

        let qualities = call(
            "app.qualitiesFor",
            json!({"platform": "netease"}),
            true,
            "",
            &mut effects,
        )
        .unwrap();
        assert!(
            qualities
                .as_array()
                .unwrap()
                .iter()
                .any(|q| q["id"] == "jyeffect" && q["isEffect"] == true)
        );
        let sim = call(
            "utils.similarity",
            json!({"a": "Pieces", "b": "pieces"}),
            true,
            "",
            &mut effects,
        )
        .unwrap();
        assert_eq!(sim.as_f64().unwrap(), 1.0);
    }
}
