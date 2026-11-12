const QUALITY_OPTIONS = {
  netease: [
    ['standard', '标准'], ['exhigh', '极高'], ['lossless', '无损'], ['hires', 'Hi-Res'],
    ['jyeffect', '鲸云音效'], ['sky', '沉浸环绕'], ['jymaster', '母带'],
  ],
  qq: [['128k', '128 kbps'], ['320k', '320 kbps'], ['flac', 'FLAC'], ['hires', 'Hi-Res'], ['master', '母带']],
  kugou: [['128k', '128 kbps'], ['320k', '320 kbps'], ['flac', 'FLAC'], ['hires', 'Hi-Res'], ['master', '母带']],
};
const PLATFORM_NAMES = { netease: '网易云音乐', qq: 'QQ 音乐', kugou: '酷狗音乐' };
const state = { platform: 'netease', songs: [], selected: null };
const $ = (selector) => document.querySelector(selector);

function showNotice(message, error = false) {
  const notice = $('#notice');
  notice.textContent = message;
  notice.classList.toggle('error', error);
  notice.hidden = !message;
}

function escapeHtml(value) {
  return String(value ?? '').replace(/[&<>"']/g, (char) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[char]);
}

function setPlatform(platform) {
  state.platform = platform;
  state.selected = null;
  document.querySelectorAll('.platform-tab').forEach((tab) => {
    const active = tab.dataset.platform === platform;
    tab.classList.toggle('active', active);
    tab.setAttribute('aria-selected', String(active));
  });
  $('#search-hint').textContent = `在${PLATFORM_NAMES[platform]}中搜索`;
  $('#download-panel').hidden = true;
  $('#quality-select').replaceChildren(...QUALITY_OPTIONS[platform].map(([value, label]) => new Option(label, value)));
  $('#result-count').textContent = '输入关键词开始搜索';
  $('#results-body').innerHTML = '<tr class="empty-row"><td colspan="5"><span class="empty-symbol" aria-hidden="true">♫</span><span>搜索结果将在这里显示</span></td></tr>';
  $('#quota-info').textContent = '';
  showNotice('');
}

function renderSongs(songs) {
  state.songs = songs;
  state.selected = null;
  $('#download-panel').hidden = true;
  $('#result-count').textContent = `找到 ${songs.length} 首歌曲`;
  if (!songs.length) {
    $('#results-body').innerHTML = '<tr class="empty-row"><td colspan="5"><span class="empty-symbol" aria-hidden="true">⌕</span><span>没有找到匹配的歌曲</span></td></tr>';
    return;
  }
  $('#results-body').innerHTML = songs.map((song, index) => {
    const cover = song.cover
      ? `<img class="track-cover" src="${escapeHtml(song.cover)}" alt="" loading="lazy" referrerpolicy="no-referrer">`
      : '<span class="track-cover placeholder" aria-hidden="true">♫</span>';
    return `<tr><td><div class="track-cell">${cover}<span class="track-title">${escapeHtml(song.name)}</span></div></td><td>${escapeHtml(song.artist)}</td><td><span class="track-album">${escapeHtml(song.album)}</span></td><td>${escapeHtml(song.duration)}</td><td><button class="choose-button" type="button" data-index="${index}">选音质</button></td></tr>`;
  }).join('');
}

async function requestJson(path, payload) {
  const response = await fetch(path, {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(payload),
  });
  const result = await response.json();
  if (!response.ok) throw new Error(result.error || '请求失败');
  return result;
}

$('#search-form').addEventListener('submit', async (event) => {
  event.preventDefault();
  const button = $('.search-button');
  const keyword = $('#keyword').value.trim();
  if (!keyword) return;
  button.disabled = true;
  button.textContent = '搜索中';
  $('#result-count').textContent = '正在搜索…';
  $('#quota-info').textContent = '';
  showNotice('');
  try {
    const result = await requestJson('/api/search', { platform: state.platform, keyword });
    renderSongs(result.songs || []);
    const remaining = result.quota?.['X-Quota-Free-Remaining'];
    if (remaining !== undefined) $('#quota-info').textContent = `免费额度剩余 ${remaining}`;
  } catch (error) {
    $('#result-count').textContent = '搜索未完成';
    showNotice(error.message, true);
  } finally {
    button.disabled = false;
    button.textContent = '搜索';
  }
});

$('#results-body').addEventListener('click', (event) => {
  const button = event.target.closest('.choose-button');
  if (!button) return;
  state.selected = state.songs[Number(button.dataset.index)];
  $('#download-heading').textContent = state.selected.name;
  $('#selected-meta').textContent = `${state.selected.artist}${state.selected.album ? ` · ${state.selected.album}` : ''}`;
  const cover = $('#selected-cover');
  cover.innerHTML = state.selected.cover ? `<img src="${escapeHtml(state.selected.cover)}" alt="">` : '♫';
  $('#download-status').textContent = '';
  $('#download-panel').hidden = false;
  $('#download-panel').scrollIntoView({ behavior: 'smooth', block: 'nearest' });
});

$('#download-button').addEventListener('click', async () => {
  if (!state.selected) return;
  const button = $('#download-button');
  const status = $('#download-status');
  button.disabled = true;
  button.lastChild.textContent = ' 下载中';
  status.textContent = '正在解析所选音质并下载到本机…';
  try {
    const result = await requestJson('/api/download', {
      platform: state.platform, song: state.selected, quality: $('#quality-select').value,
    });
    status.textContent = `已保存：${result.path}（${(result.bytes / 1024 / 1024).toFixed(1)} MB，${result.format}）`;
  } catch (error) {
    status.textContent = error.message;
  } finally {
    button.disabled = false;
    button.lastChild.textContent = ' 下载';
  }
});

document.querySelectorAll('.platform-tab').forEach((tab) => tab.addEventListener('click', () => setPlatform(tab.dataset.platform)));

fetch('/api/status').then((response) => response.json()).then((status) => {
  const label = $('#connection-status');
  const dot = $('.status-dot');
  if (status.configured) {
    label.textContent = '本地服务已连接';
    dot.classList.add('ready');
  } else {
    label.textContent = '等待 API Key';
    dot.classList.add('error');
    showNotice('请在启动服务前设置 CHKSZ_API_KEY 环境变量。Key 不会保存在网页文件中。', true);
  }
}).catch(() => {
  $('#connection-status').textContent = '本地服务未连接';
  $('.status-dot').classList.add('error');
});

setPlatform('netease');
