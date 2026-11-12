from __future__ import annotations

import json
import mimetypes
import os
import re
import subprocess
import sys
import urllib.error
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


ROOT = Path(__file__).resolve().parent
SKILL = Path.home() / ".codex" / "skills" / "chksz-music-api"
REQUEST_SCRIPT = SKILL / "scripts" / "chksz_request.py"
PREFERENCES = SKILL / "references" / "user-preferences.json"
HOST = "127.0.0.1"
PORT = int(os.environ.get("MUSIC_SITE_PORT", "8765"))
PLATFORMS = {"netease", "qq", "kugou"}
QUALITY = {
    "netease": {"标准": "standard", "极高": "exhigh", "无损": "lossless", "Hi-Res": "hires", "鲸云音效": "jyeffect", "沉浸环绕": "sky", "母带": "jymaster"},
    "qq": {"128 kbps": "128k", "320 kbps": "320k", "FLAC": "flac", "Hi-Res": "hires", "母带": "master"},
    "kugou": {"128 kbps": "128k", "320 kbps": "320k", "FLAC": "flac", "Hi-Res": "hires", "母带": "master"},
}
INVALID_NAME = re.compile(r'[<>:"/\\|?*\x00-\x1f]')


class AppError(Exception):
    def __init__(self, message: str, status: int = 400):
        self.message = message
        self.status = status


def run_client(args: list[str]) -> dict:
    if not REQUEST_SCRIPT.is_file():
        raise AppError("未找到 chksz-music-api skill，请先安装该 skill。", 500)
    result = subprocess.run(
        [sys.executable, str(REQUEST_SCRIPT), *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=90,
        check=False,
    )
    try:
        payload = json.loads(result.stdout)
    except json.JSONDecodeError:
        raise AppError("音乐接口返回了无法识别的响应。", 502) from None
    if payload.get("status") == "configuration_error":
        raise AppError("未检测到有效的 CHKSZ_API_KEY 环境变量。", 401)
    if result.returncode:
        status = payload.get("status")
        message = payload.get("data", {}).get("msg") if isinstance(payload.get("data"), dict) else None
        if status == 429:
            message = "请求过于频繁，请稍后再试。"
        raise AppError(message or "音乐接口请求失败。", status if isinstance(status, int) else 502)
    return payload


def unwrap_list(payload: dict) -> list[dict]:
    data = payload.get("data")
    if isinstance(data, list):
        return [item for item in data if isinstance(item, dict)]
    if isinstance(data, dict):
        for key in ("list", "songs", "result", "data"):
            value = data.get(key)
            if isinstance(value, list):
                return [item for item in value if isinstance(item, dict)]
        result = data.get("result")
        if isinstance(result, dict) and isinstance(result.get("songs"), list):
            return [item for item in result["songs"] if isinstance(item, dict)]
    return []


def normalize_song(platform: str, item: dict, index: int) -> dict:
    return {
        "index": item.get("n", index + 1),
        "id": str(item.get("id") or item.get("mid") or item.get("songid") or item.get("songmid") or ""),
        "name": str(item.get("name") or item.get("songname") or item.get("title") or "未知歌曲"),
        "artist": str(item.get("singer") or item.get("artist") or item.get("artists") or "未知歌手"),
        "album": str(item.get("album") or item.get("albumname") or ""),
        "duration": str(item.get("duration") or item.get("interval") or ""),
        "cover": str(item.get("cover") or item.get("pic") or item.get("picUrl") or ""),
    }


def safe_file_part(value: str) -> str:
    value = INVALID_NAME.sub("_", value)
    return re.sub(r"\s+", " ", value).strip().rstrip(". ") or "未知歌曲"


def search(platform: str, keyword: str) -> dict:
    if platform not in PLATFORMS:
        raise AppError("不支持的音乐平台。")
    keyword = keyword.strip()
    if not keyword or len(keyword) > 100:
        raise AppError("请输入 1 至 100 个字符的歌名或歌手。")
    if platform == "netease":
        args = ["netease-search", "--keyword", keyword, "--limit", "30"]
    elif platform == "qq":
        args = ["qq-search", "--msg", keyword, "--num", "30"]
    else:
        args = ["kugou-search", "--msg", keyword]
    payload = run_client(args)
    songs = [normalize_song(platform, item, i) for i, item in enumerate(unwrap_list(payload))]
    return {"songs": songs, "quota": payload.get("headers", {})}


def track_request(platform: str, song_id: str, quality: str) -> dict:
    if platform not in PLATFORMS or quality not in QUALITY[platform].values():
        raise AppError("平台或音质参数无效。")
    if not song_id or len(song_id) > 150:
        raise AppError("歌曲标识无效。")
    if platform == "netease":
        args = ["netease-track", "--id", song_id, "--level", quality, "--type", "json"]
    elif platform == "qq":
        args = ["qq-track", "--mid", song_id, "--size", quality]
    else:
        args = ["kugou-track", "--id", song_id, "--size", quality]
    payload = run_client(args)
    data = payload.get("data")
    if isinstance(data, dict) and isinstance(data.get("data"), dict):
        data = data["data"]
    if not isinstance(data, dict) or not data.get("url"):
        raise AppError("该歌曲暂不提供所选音质。", 404)
    return data


def download(platform: str, song: dict, quality: str) -> dict:
    data = track_request(platform, str(song.get("id", "")), quality)
    url = data.get("url")
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme not in {"http", "https"} or not parsed.netloc:
        raise AppError("音乐源返回了无效下载地址。", 502)
    preferences = json.loads(PREFERENCES.read_text(encoding="utf-8"))
    max_bytes = int(preferences["max_file_size_bytes"])
    output_dir = Path(preferences["download_directory"]).expanduser()
    output_dir.mkdir(parents=True, exist_ok=True)
    title = safe_file_part(str(data.get("name") or data.get("songname") or song.get("name") or "未知歌曲"))
    artist = safe_file_part(str(data.get("artist") or data.get("singer") or song.get("artist") or "未知歌手"))
    extension = str(data.get("format") or Path(parsed.path).suffix.lstrip(".") or "mp3").lower()
    if not re.fullmatch(r"[a-z0-9]{1,10}", extension):
        extension = "mp3"
    stem = f"{title}-{artist}"
    target = output_dir / f"{stem}.{extension}"
    suffix = 2
    while target.exists() or target.with_suffix(target.suffix + ".part").exists():
        target = output_dir / f"{stem} ({suffix}).{extension}"
        suffix += 1
    temporary = target.with_suffix(target.suffix + ".part")
    request = urllib.request.Request(url, headers={"User-Agent": "chksz-codex-skill/1.0"})
    total = 0
    try:
        with urllib.request.urlopen(request, timeout=90) as response, temporary.open("xb") as output:
            length = response.headers.get("Content-Length")
            if length and int(length) >= max_bytes:
                raise AppError("文件超过 skill 中设置的大小上限。", 413)
            while chunk := response.read(1024 * 1024):
                total += len(chunk)
                if total >= max_bytes:
                    raise AppError("文件超过 skill 中设置的大小上限。", 413)
                output.write(chunk)
        temporary.replace(target)
    except AppError:
        temporary.unlink(missing_ok=True)
        raise
    except (urllib.error.URLError, OSError, ValueError) as error:
        temporary.unlink(missing_ok=True)
        raise AppError("下载失败，请稍后重试。", 502) from error
    return {"path": str(target), "bytes": total, "quality": quality, "format": extension}


class Handler(BaseHTTPRequestHandler):
    def send_json(self, status: int, value: dict) -> None:
        body = json.dumps(value, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self) -> None:
        if self.path == "/api/status":
            key = os.environ.get("CHKSZ_API_KEY", "")
            self.send_json(200, {"configured": key.startswith("chksz_")})
            return
        path = "/index.html" if self.path == "/" else self.path
        file_path = (ROOT / path.lstrip("/")).resolve()
        if ROOT not in file_path.parents and file_path != ROOT:
            self.send_error(404)
            return
        if not file_path.is_file():
            self.send_error(404)
            return
        content = file_path.read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", mimetypes.guess_type(file_path.name)[0] or "application/octet-stream")
        self.send_header("Content-Length", str(len(content)))
        self.end_headers()
        self.wfile.write(content)

    def do_POST(self) -> None:
        if self.path not in {"/api/search", "/api/download"}:
            self.send_json(404, {"error": "接口不存在。"})
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if length > 200_000:
                raise AppError("请求内容过大。", 413)
            payload = json.loads(self.rfile.read(length))
            if self.path == "/api/search":
                result = search(str(payload.get("platform", "")), str(payload.get("keyword", "")))
            else:
                result = download(str(payload.get("platform", "")), payload.get("song", {}), str(payload.get("quality", "")))
            self.send_json(200, result)
        except AppError as error:
            self.send_json(error.status, {"error": error.message})
        except (json.JSONDecodeError, KeyError, TypeError, ValueError):
            self.send_json(400, {"error": "请求参数无效。"})
        except subprocess.TimeoutExpired:
            self.send_json(504, {"error": "音乐接口响应超时。"})
        except Exception:
            self.send_json(500, {"error": "本地服务发生错误。"})

    def log_message(self, format: str, *args: object) -> None:
        print(f"{self.client_address[0]} - {format % args}")


if __name__ == "__main__":
    print(f"音乐下载站已启动: http://{HOST}:{PORT}")
    ThreadingHTTPServer((HOST, PORT), Handler).serve_forever()
