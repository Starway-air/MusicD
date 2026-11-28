/**
 * @name ChKSz 音乐来源
 * @version 1.0.0
 * @description 通过个人 ChKSz API Key 搜索和解析网易云、QQ 与酷狗音乐
 * @homepage https://api.chksz.com/
 */
(() => {
  const root = 'https://api.chksz.com';
  const sharedQualities = ['128k', '320k', 'flac', 'hires', 'master'];
  const platforms = {
    wy: { search: '/api/163_search', resolve: '/api/163_music', qualities: ['standard', 'exhigh', 'lossless', 'hires', 'jyeffect', 'sky', 'jymaster'] },
    tx: { search: '/api/qq_music', resolve: '/api/qq_music', qualities: sharedQualities },
    kg: { search: '/api/kugou_music', resolve: '/api/kugou_music', qualities: sharedQualities },
  };

  function configuredKey() {
    return String(lx.currentScriptInfo.config?.apiKey || globalThis.__config?.apiKey || '').trim();
  }

  function mediaUrl(value, key) {
    if (typeof value !== 'string' || !value.trim()) return null;
    const parsed = new URL(value, root);
    const target = parsed.href;
    if (!/^https?:\/\//i.test(target) || /[?&]apikey=/i.test(target) || target.includes(key) || target.includes(encodeURIComponent(key))) {
      throw Error('ChKSz 返回了无效的音频地址');
    }
    return target;
  }

  function request(path, params, allowMediaRedirect = false) {
    const key = configuredKey();
    if (!key) throw Error('请在 ChKSz 插件配置中填写个人 API Key');
    const url = root + path + '?' + new URLSearchParams({ ...params, apikey: key }).toString();
    return new Promise((resolve, reject) => {
      lx.request(url, { method: 'GET', timeout: 12000, followRedirects: false }, (error, response, body) => {
        if (error) return reject(Error('无法连接 ChKSz 音乐服务'));
        const code = Number(body?.code || response.statusCode);
        if (code === 401 || response.statusCode === 401) return reject(Error('ChKSz API Key 无效，请检查登录配置'));
        if (code === 402 || response.statusCode === 402) return reject(Error('ChKSz API 额度已用完'));
        if (code === 429 || response.statusCode === 429) return reject(Error('ChKSz 请求过于频繁，请稍后再试'));
        if (allowMediaRedirect && [301, 302, 303, 307, 308].includes(response.statusCode)) {
          try {
            const location = mediaUrl(response.headers.location, key);
            if (location) return resolve({ url: location });
          } catch (error) {
            return reject(error);
          }
        }
        if (response.statusCode < 200 || response.statusCode >= 300 || (code >= 400 && code <= 599)) {
          return reject(Error(`ChKSz 返回错误码 ${code >= 400 ? code : response.statusCode}`));
        }
        if (!body || typeof body !== 'object') return reject(Error('ChKSz 返回了无法识别的响应'));
        resolve(body);
      });
    });
  }

  function first(object, keys) {
    return keys.map(key => object?.[key]).find(value => value != null && value !== '');
  }

  function rows(body) {
    const candidates = [body, body.list, body.songs, body.result?.songs, body.data?.list, body.data?.songs, body.data];
    return candidates.find(Array.isArray) || [];
  }

  function durationSeconds(value) {
    if (typeof value === 'string' && value.includes(':')) {
      const [minutes, seconds] = value.split(':').map(Number);
      return minutes * 60 + seconds;
    }
    const number = Number(value);
    return Number.isFinite(number) && number > 0 ? Math.floor(number > 10000 ? number / 1000 : number) : null;
  }

  function artist(row) {
    const value = first(row, ['singer', 'artist', 'artists', 'ar']);
    return Array.isArray(value) ? value.map(entry => entry?.name || entry).filter(Boolean).join(' / ') : String(value || '');
  }

  async function search(source, info) {
    const keyword = String(info.keyword || info.query || '').trim();
    if (!keyword) return [];
    const params = source === 'wy' ? { keyword, limit: 30, offset: 0 } : source === 'tx' ? { msg: keyword, num: 30 } : { msg: keyword };
    const body = await request(platforms[source].search, params);
    return rows(body).slice(0, 30).map(row => {
      const id = first(row, source === 'tx' ? ['mid', 'songmid', 'id'] : ['id', 'songid', 'hash']);
      const title = first(row, ['name', 'songname', 'title']);
      const album = first(row, ['album', 'albumname', 'al']);
      return id == null || !title ? null : {
        id: String(id), title: String(title), artist: artist(row),
        album: typeof album === 'object' ? String(album.name || album.title || '') : String(album || ''),
        durationSeconds: durationSeconds(first(row, ['duration', 'dt', 'interval'])),
        coverUrl: first(row, ['cover', 'pic', 'picUrl']) || album?.picUrl,
      };
    }).filter(Boolean);
  }

  async function musicUrl(source, info) {
    const quality = info.type;
    if (!platforms[source].qualities.includes(quality)) throw Error('该平台不支持所选音质');
    const id = first(info.musicInfo, ['id', 'songmid', 'songId', 'hash']);
    if (!id) throw Error('曲目缺少资源 ID');
    const params = source === 'wy' ? { id, level: quality, type: 'json' } : source === 'tx' ? { mid: id, size: quality } : { id, size: quality };
    const body = await request(platforms[source].resolve, params, true);
    const data = Array.isArray(body.data) ? body.data[0] : body.data;
    const row = [data, body.result, body].find(value => first(value, ['url', 'play_url', 'download_url']));
    if (!row) throw Error('来源未返回下载地址，暂不能确认该档音质');
    const lyric = first(row, ['yrc', 'lrc', 'lyric', 'lyrics']) || first(body, ['yrc', 'lrc', 'lyric', 'lyrics']);
    return {
      url: mediaUrl(first(row, ['url', 'play_url', 'download_url']), configuredKey()),
      format: first(row, ['format', 'type']),
      quality: first(row, ['level', 'quality', 'qualityId']),
      bitrate: first(row, ['bitrate', 'br']),
      sampleRate: first(row, ['sampleRate', 'sample_rate', 'sr']),
      bitDepth: first(row, ['bitDepth', 'bit_depth']),
      codec: first(row, ['codec', 'audioCodec']),
      size: first(row, ['fileSize', 'filesize', 'file_size', 'size']),
      lyrics: typeof lyric === 'string' ? lyric : lyric?.lyric,
    };
  }

  lx.on(lx.EVENT_NAMES.request, ({ source, action, info }) => {
    if (!Object.hasOwn(platforms, source)) throw Error('ChKSz 暂不支持此平台');
    if (action === 'search') return search(source, info);
    if (action === 'musicUrl') return musicUrl(source, info);
    throw Error('ChKSz 不支持此操作');
  });

  lx.send(lx.EVENT_NAMES.inited, {
    status: true,
    sources: Object.fromEntries(Object.entries(platforms).map(([id, platform]) => [id, {
      type: 'music', actions: ['search', 'musicUrl'], qualitys: platform.qualities,
    }])),
    configFields: [{ key: 'apiKey', name: 'ChKSz API Key', label: 'ChKSz API Key', type: 'password', secret: true, required: true }],
  });
})();
