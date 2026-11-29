const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const VIEWS = [
  ['today', '今天'],
  ['week', '未来 7 天'],
  ['later', '稍后处理'],
  ['all', '全部待办'],
  ['done', '已完成'],
];
const PROVIDERS = [
  ['deepseek', 'DeepSeek'],
  ['qwen', '通义千问（阿里云）'],
  ['glm', '智谱 GLM'],
  ['openai', 'OpenAI'],
  ['gemini', 'Google Gemini'],
];
const KEY_LINKS = {
  deepseek: 'https://platform.deepseek.com/api_keys',
  qwen: 'https://bailian.console.aliyun.com/',
  glm: 'https://open.bigmodel.cn/usercenter/apikeys',
  openai: 'https://platform.openai.com/api-keys',
  gemini: 'https://aistudio.google.com/apikey',
};

const state = { view: 'today', category: '', query: '', settings: null, openRaw: new Set(), editing: null, confirmDel: null };
const listEl = document.getElementById('list');
const sideEl = document.getElementById('side');

function hasKey() {
  const s = state.settings;
  return s && Object.values(s.providers).some((p) => p.api_key && p.api_key.trim());
}

// ---------- 侧边栏 ----------
async function renderSide() {
  const c = await invoke('counts');
  const nav = (key, label, badge = '') =>
    `<div class="nav ${state.view === key && !state.category ? 'active' : ''}" data-view="${key}"><span>${label}</span>${badge}</div>`;
  let h = '<h1>随手记</h1>';
  for (const [k, label] of VIEWS) {
    let badge = '';
    if (k === 'today' && c.today) {
      badge = c.overdue ? `<span class="badge red">${c.today}</span>` : `<span class="badge">${c.today}</span>`;
    }
    h += nav(k, label, badge);
  }
  h += '<div class="group">分类</div>';
  for (const cat of state.settings.categories) {
    h += `<div class="nav ${state.category === cat ? 'active' : ''}" data-cat="${esc(cat)}"><span>${esc(cat)}</span></div>`;
  }
  h += '<div class="spacer"></div>';
  h += nav('settings', '设置');
  sideEl.innerHTML = h;
}

sideEl.addEventListener('click', (e) => {
  const n = e.target.closest('.nav');
  if (!n) return;
  state.editing = null;
  if (n.dataset.cat !== undefined) { state.category = n.dataset.cat; state.view = 'all'; }
  else { state.category = ''; state.view = n.dataset.view; }
  document.getElementById('search').value = '';
  state.query = '';
  refresh();
});

// ---------- 列表 ----------
function card(it) {
  const od = isOverdue(it);
  const cls = ['card', od ? 'overdue' : '', it.needs_review && !it.done ? 'review' : '', it.done ? 'done' : ''].join(' ');
  let status = '';
  if (it.ai_status === 'pending') status = '<span>· AI 整理中…</span>';
  else if (it.ai_status === 'failed') status = '<span>· AI 整理失败，稍后重试</span>';
  const review = it.needs_review && !it.done
    ? `<span class="review-note">· ${it.due_at && it.kind !== 'none' && !/[天周号日点:：]/.test(it.raw) ? '没说时间，用了默认，请确认' : '请确认时间'}</span>`
    : '';
  const acts = it.done
    ? `<button class="link" data-act="reopen">恢复</button><button class="link" data-act="del">${state.confirmDel === it.id ? '确认删除？' : '删除'}</button>`
    : `<button class="link" data-act="edit">修改</button><button class="link" data-act="tomorrow">推到明天</button><button class="link" data-act="del">${state.confirmDel === it.id ? '确认删除？' : '删除'}</button>`;
  let h = `<div class="${cls}" data-id="${it.id}">
    <div class="row1">
      <button class="chk" data-act="${it.done ? 'reopen' : 'done'}" title="${it.done ? '恢复' : '完成'}">${it.done ? '✓' : ''}</button>
      <div class="title">${esc(it.title)}</div>
      ${it.category ? `<span class="tag">${esc(it.category)}</span>` : ''}
    </div>
    <div class="row2">
      <span class="when ${od ? 'overdue' : ''}">${esc(fmtWhen(it))}${od ? ' · ' + overdueText(it) : ''}</span>
      ${review}${status}
      <button class="link" data-act="raw">${state.openRaw.has(it.id) ? '收起原话' : '原话'}</button>
      <span class="acts">${acts}</span>
    </div>`;
  if (state.openRaw.has(it.id)) {
    h += `<div class="raw">${esc(it.raw)}${it.note ? '\n补充：' + esc(it.note) : ''}</div>`;
  }
  if (state.editing === it.id) h += editForm(it);
  return h + '</div>';
}

function editForm(it) {
  const cats = ['', ...state.settings.categories];
  return `<div class="edit">
    <label>标题</label><input name="title" value="${esc(it.title)}" />
    <label>提醒方式</label>
    <select name="kind">
      <option value="remind" ${it.kind === 'remind' ? 'selected' : ''}>到点提醒</option>
      <option value="deadline" ${it.kind === 'deadline' ? 'selected' : ''}>截止（提前一天提醒）</option>
      <option value="none" ${it.kind === 'none' ? 'selected' : ''}>不提醒，稍后处理</option>
    </select>
    <label>时间</label><input name="due" type="datetime-local" value="${toInputDt(it.due_at)}" />
    <label>分类</label>
    <select name="category">${cats.map((c) => `<option value="${esc(c)}" ${c === it.category ? 'selected' : ''}>${c ? esc(c) : '未分类'}</option>`).join('')}</select>
    <div class="btns"><button class="primary" data-act="save">保存</button><button data-act="cancel">取消</button></div>
  </div>`;
}

function groupByDay(items) {
  let h = '';
  let last = '';
  for (const it of items) {
    const d = it.due_at ? parseDt(it.due_at) : null;
    let label = d ? dayLabel(d) : '没有时间';
    if (d && isOverdue(it) && d.toDateString() !== new Date().toDateString()) label = '已过期';
    if (label !== last) { h += `<div class="day">${esc(label)}</div>`; last = label; }
    h += card(it);
  }
  return h;
}

async function renderList() {
  if (state.view === 'settings') return renderSettings();
  const view = state.query ? 'search' : state.view;
  const items = await invoke('list_items', { view, category: state.category || null, query: state.query || null });
  const title = state.query ? `搜索「${state.query}」` : state.category || VIEWS.find(([k]) => k === state.view)[1];
  let h = `<h2>${esc(title)}</h2>`;
  if (!hasKey()) {
    h += '<div class="banner">还没设置 AI。现在只按本地规则识别时间，标题就是原话。<a data-act="go-settings">去设置 AI</a></div>';
  }
  if (!items.length) {
    const tips = { today: '今天没有要做的事。按快捷键随手记一条吧。', done: '还没有完成的事。' };
    h += `<div class="empty">${tips[state.view] || '这里是空的。'}</div>`;
  } else if (state.view === 'week' && !state.query && !state.category) {
    h += groupByDay(items);
  } else {
    h += items.map(card).join('');
  }
  listEl.innerHTML = h;
}

async function refresh() {
  await renderSide();
  if (state.editing === null && state.view !== 'settings') await renderList();
  else if (state.view === 'settings' && !listEl.querySelector('.settings')) await renderList();
}

listEl.addEventListener('click', async (e) => {
  const btn = e.target.closest('[data-act]');
  if (!btn) return;
  const act = btn.dataset.act;
  if (act === 'go-settings') { state.view = 'settings'; state.category = ''; return refresh(); }
  const cardEl = btn.closest('.card');
  if (!cardEl) return;
  const id = Number(cardEl.dataset.id);
  try {
    if (act === 'done') await invoke('complete_item', { id });
    else if (act === 'reopen') await invoke('reopen_item', { id });
    else if (act === 'tomorrow') await invoke('snooze_item', { id, mode: 'tomorrow' });
    else if (act === 'raw') { state.openRaw.has(id) ? state.openRaw.delete(id) : state.openRaw.add(id); await renderList(); }
    else if (act === 'edit') { state.editing = id; await renderList(); }
    else if (act === 'cancel') { state.editing = null; await renderList(); }
    else if (act === 'del') {
      if (state.confirmDel === id) { state.confirmDel = null; await invoke('delete_item', { id }); }
      else { state.confirmDel = id; await renderList(); setTimeout(() => { if (state.confirmDel === id) { state.confirmDel = null; renderList(); } }, 4000); }
    } else if (act === 'save') {
      const f = cardEl.querySelector('.edit');
      const kind = f.querySelector('[name=kind]').value;
      const due = f.querySelector('[name=due]').value;
      await invoke('update_item', {
        id,
        title: f.querySelector('[name=title]').value,
        category: f.querySelector('[name=category]').value,
        kind,
        dueAt: kind === 'none' ? null : (due || null),
      });
      state.editing = null;
      await refresh();
    }
  } catch (err) {
    alertInline(cardEl, err);
  }
});

function alertInline(el, msg) {
  const m = document.createElement('div');
  m.className = 'msg err';
  m.textContent = String(msg);
  el.appendChild(m);
  setTimeout(() => m.remove(), 4000);
}

// ---------- 顶部：快速记录和搜索 ----------
const quick = document.getElementById('quick');
quick.addEventListener('keydown', async (e) => {
  if (e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
  const v = quick.value.trim();
  if (!v) return;
  quick.value = '';
  await invoke('add_item', { raw: v });
});

let searchTimer;
document.getElementById('search').addEventListener('input', (e) => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    state.query = e.target.value.trim();
    if (state.view === 'settings') state.view = 'all';
    state.editing = null;
    refresh();
  }, 250);
});

// ---------- 设置 ----------
let draft = null;
let draftProvider = null;

function renderSettings() {
  if (!draft) draft = JSON.parse(JSON.stringify(state.settings));
  if (!draftProvider) draftProvider = draft.provider;
  const p = draft.providers[draftProvider];
  const opts = (sel) => PROVIDERS.map(([k, n]) => `<option value="${k}" ${k === sel ? 'selected' : ''}>${n}</option>`).join('');
  listEl.innerHTML = `<div class="settings">
    <h2>设置</h2>
    <section>
      <h3>AI 服务</h3>
      <div class="row"><label>使用</label><select id="s-provider">${opts(draft.provider)}</select></div>
      <div class="row"><label>备用</label><select id="s-fallback"><option value="">不用备用</option>${opts(draft.fallback)}</select></div>
      <p class="help">主服务调不通时自动改用备用。每家的 API Key 分开保存，只存在这台电脑上。</p>
      <h3 style="margin-top:14px">填写各家的 API Key</h3>
      <div class="providers">${PROVIDERS.map(([k, n]) => `<button data-p="${k}" class="${k === draftProvider ? 'on' : ''}">${n}${draft.providers[k].api_key ? ' ✓' : ''}</button>`).join('')}</div>
      <div class="row"><label>API Key</label><input id="s-key" type="password" value="${esc(p.api_key)}" placeholder="粘贴 ${esc(PROVIDERS.find(([k]) => k === draftProvider)[1])} 的 API Key" /></div>
      <div class="row"><label>模型</label><input id="s-model" value="${esc(p.model)}" /></div>
      <div class="row"><label>接口地址</label><input id="s-url" value="${esc(p.base_url)}" /></div>
      <p class="help">申请 Key：${esc(KEY_LINKS[draftProvider])}（复制到浏览器打开）。模型和接口地址一般不用改。</p>
      <button id="s-test">用例句测试</button>
      <div id="s-test-msg" class="msg"></div>
    </section>
    <section>
      <h3>分类</h3>
      <textarea id="s-cats" rows="5" style="width:100%">${esc(draft.categories.join('\n'))}</textarea>
      <p class="help">一行一个，建议不超过 5 个。AI 会从这里面选。</p>
    </section>
    <section>
      <h3>快捷键与启动</h3>
      <div class="row"><label>记录快捷键</label><input id="s-hotkey" value="${esc(draft.hotkey)}" /></div>
      <p class="help">格式例如 CommandOrControl+Shift+Space、Alt+Space、CommandOrControl+Shift+J。CommandOrControl 在 Mac 上是 ⌘，在 Windows 上是 Ctrl。</p>
      <div class="row"><label>开机自动启动</label><input id="s-auto" type="checkbox" style="justify-self:start" ${draft.autostart ? 'checked' : ''} /></div>
    </section>
    <button class="primary" id="s-save">保存设置</button>
    <span id="s-save-msg" class="msg"></span>
  </div>`;
}

function readDraft() {
  if (!listEl.querySelector('.settings')) return;
  const p = draft.providers[draftProvider];
  p.api_key = document.getElementById('s-key').value.trim();
  p.model = document.getElementById('s-model').value.trim();
  p.base_url = document.getElementById('s-url').value.trim();
  draft.provider = document.getElementById('s-provider').value;
  draft.fallback = document.getElementById('s-fallback').value;
  draft.categories = document.getElementById('s-cats').value.split('\n').map((s) => s.trim()).filter(Boolean);
  draft.hotkey = document.getElementById('s-hotkey').value.trim();
  draft.autostart = document.getElementById('s-auto').checked;
}

listEl.addEventListener('click', async (e) => {
  if (state.view !== 'settings') return;
  const pb = e.target.closest('[data-p]');
  if (pb) { readDraft(); draftProvider = pb.dataset.p; renderSettings(); return; }
  if (e.target.id === 's-test') {
    readDraft();
    const msg = document.getElementById('s-test-msg');
    msg.className = 'msg';
    msg.textContent = '测试中…';
    try {
      msg.textContent = await invoke('test_ai', { cfg: draft.providers[draftProvider] });
      msg.className = 'msg ok';
    } catch (err) {
      msg.textContent = '不能用：' + err;
      msg.className = 'msg err';
    }
  }
  if (e.target.id === 's-save') {
    readDraft();
    const msg = document.getElementById('s-save-msg');
    try {
      await invoke('save_settings', { s: draft });
      state.settings = await invoke('get_settings');
      draft = null;
      msg.textContent = '';
      renderSettings();
      await renderSide();
      const m2 = document.getElementById('s-save-msg');
      m2.className = 'msg ok';
      m2.textContent = '  已保存';
    } catch (err) {
      msg.className = 'msg err';
      msg.textContent = '  ' + err;
    }
  }
});

listEl.addEventListener('change', (e) => {
  if (state.view === 'settings' && e.target.id === 's-provider') {
    readDraft();
    draftProvider = draft.provider;
    renderSettings();
  }
});

// 离开设置页时丢弃没保存的草稿
sideEl.addEventListener('click', () => { draft = null; draftProvider = null; }, true);

async function init() {
  state.settings = await invoke('get_settings');
  if (!hasKey()) state.view = 'today';
  await refresh();
  listen('items-changed', refresh);
  setInterval(refresh, 60000);
}
init();
