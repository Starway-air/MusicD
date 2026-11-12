# 声场音乐下载站

本地网页支持网易云音乐、QQ 音乐和酷狗搜索，并按选定的接口原生音质下载。API Key 只由本地 Python 服务读取，不会发送给浏览器。

## 启动

需要 Python 3。Windows PowerShell 中运行：

```powershell
$env:CHKSZ_API_KEY = "chksz_你的个人Key"
python .\server.py
```

然后打开 <http://127.0.0.1:8765>。请在启动服务前设置 Key；不要把 Key 写进网页文件。

下载目录、文件大小限制和命名规则读取 `chksz-music-api` skill 的 `references/user-preferences.json`。网站绑定本机回环地址，不会监听局域网。

## 音质

- 网易云：标准、极高、无损、Hi-Res、鲸云音效、沉浸环绕、母带
- QQ 音乐与酷狗：128 kbps、320 kbps、FLAC、Hi-Res、母带

歌曲搜索和详情请求使用 skill 自带的 `chksz_request.py`。下载请求会使用所选的原生音质，并沿用 skill 的下载目录、文件命名与严格大小限制。
