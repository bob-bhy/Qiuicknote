const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const VIEWS = [
  ['today', '今天', 'sun'],
  ['upcoming', '接下来', 'upcoming'],
  ['calendar', '日历', 'calendar'],
  ['later', '稍后处理', 'inbox'],
  ['all', '全部待办', 'layers'],
  ['done', '已完成', 'checkCircle'],
];
const SUBTITLE = {
  today: () => { const d = new Date(); return `${d.getMonth() + 1}月${d.getDate()}日 ${WD[d.getDay()]}`; },
  upcoming: () => '以后所有有时间的待办，按日期排好',
  later: () => '没写时间的待办都在这里，想好时间再设置',
  all: () => '所有没完成的待办',
  done: () => '最近完成的事',
};
const PROVIDERS = [
  ['deepseek', 'DeepSeek'],
  ['qwen', '通义千问'],
  ['glm', '智谱 GLM'],
  ['openai', 'OpenAI'],
  ['gemini', 'Gemini'],
];
const KEY_LINKS = {
  deepseek: 'https://platform.deepseek.com/api_keys',
  qwen: 'https://bailian.console.aliyun.com/',
  glm: 'https://open.bigmodel.cn/usercenter/apikeys',
  openai: 'https://platform.openai.com/api-keys',
  gemini: 'https://aistudio.google.com/apikey',
};
// 各家最新的模型（2026 年 11 月）。整理一句话用快的就够了；想要更准可以选最强的。
const MODEL_SUGGEST = {
  deepseek: [['deepseek-flash', 'V4.1 Flash · 推荐'], ['deepseek-v4-pro', 'V4 Pro · 最强']],
  qwen: [['qwen3.8-flash', 'Qwen3.8 Flash · 推荐'], ['qwen4-max', 'Qwen4 Max · 最强']],
  glm: [['glm-5.3-flash', 'GLM-5.3 Flash · 推荐'], ['glm-5.3', 'GLM-5.3 · 最强']],
  openai: [['gpt-6.2-sol', 'GPT-6.2 Sol · 推荐'], ['gpt-6-luna', 'GPT-6 Luna · 最便宜'], ['gpt-6.2-astra', 'GPT-6.2 Astra · 最强']],
  gemini: [['gemini-4-hydrogen', 'Gemini 4 Hydrogen · 推荐，有免费额度'], ['gemini-4-carbon', 'Gemini 4 Carbon · 最强，需付费']],
};

const state = {
  view: 'today', category: '', query: '', settings: null, counts: null,
  openRaw: new Set(), editing: null, titleEdit: null, confirmDel: null, flashId: null,
  catEdit: null, catAdding: false, catConfirmDel: null,
  update: null, updating: false, updateMsg: '', hotkeyError: null,
  calMonth: null, calSel: null, models: {},
};
const $ = (id) => document.getElementById(id);
const listEl = $('list');
const sideEl = $('side');
const headEl = $('head');
const quick = $('quick');
const previewEl = $('preview');

function hasKey() {
  const s = state.settings;
  return s && Object.values(s.providers).some((p) => p.api_key && p.api_key.trim());
}
const catIndex = (c) => state.settings.categories.indexOf(c);

let toastTimer;
function toast(text, err = false) {
  const t = $('toast');
  t.className = 'toast' + (err ? ' err' : '');
  t.innerHTML = icon(err ? 'bell' : 'check') + `<span>${esc(text)}</span>`;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.add('hidden'), err ? 4000 : 2600);
}

// ---------- 侧边栏 ----------
async function renderSide() {
  const c = (state.counts = await invoke('counts'));
  const num = { today: c.today, upcoming: c.upcoming, later: c.later };
  const isActive = (k) => (state.view === k && !state.category && !state.query ? 'active' : '');
  let h = `<div class="brand"><div class="logo">${icon('check')}</div><span>随手记</span></div>`;
  for (const [k, label, ic] of VIEWS) {
    const n = num[k];
    let badge = '';
    if (k === 'today' && c.overdue) badge = `<span class="count red" title="${c.overdue} 件已过期">${n}</span>`;
    else if (n) badge = `<span class="count">${n}</span>`;
    h += `<div class="nav ${isActive(k)}" data-view="${k}">${icon(ic)}<span class="label">${label}</span>${badge}</div>`;
  }
  h += `<div class="group"><span>分类</span><button class="icon-btn xs" data-cat-act="add" title="新建分类">${icon('plus')}</button></div>`;
  state.settings.categories.forEach((cat, i) => {
    const n = c.categories[cat] || 0;
    if (state.catEdit === cat) {
      h += `<div class="nav editing"><i class="dot" style="--c:${catColor(i)}"></i><input class="cat-input" data-old="${esc(cat)}" value="${esc(cat)}" maxlength="12" /></div>`;
    } else if (state.catConfirmDel === cat) {
      h += `<div class="nav confirm"><span class="label">删除分类「${esc(cat)}」？${n ? `其中 ${n} 条待办会变成未分类。` : ''}</span>
        <button class="mini danger" data-cat-act="del-yes" data-cat="${esc(cat)}">删除</button><button class="mini" data-cat-act="del-no">取消</button></div>`;
    } else {
      h += `<div class="nav cat ${state.category === cat && !state.query ? 'active' : ''}" data-cat="${esc(cat)}">
        <i class="dot" style="--c:${catColor(i)}"></i><span class="label">${esc(cat)}</span>${n ? `<span class="count">${n}</span>` : ''}
        <span class="cat-tools"><button class="icon-btn xs" data-cat-act="rename" data-cat="${esc(cat)}" title="改名">${icon('edit')}</button><button class="icon-btn xs danger" data-cat-act="del" data-cat="${esc(cat)}" title="删除">${icon('trash')}</button></span></div>`;
    }
  });
  if (state.catAdding) {
    h += `<div class="nav editing"><i class="dot" style="--c:${catColor(state.settings.categories.length)}"></i><input class="cat-input" data-old="" placeholder="新分类，回车保存" maxlength="12" /></div>`;
  }
  h += '<div class="spacer"></div>';
  h += `<div class="nav ${isActive('settings')}" data-view="settings">${icon('settings')}<span class="label">设置</span></div>`;
  sideEl.innerHTML = h;
  const ci = sideEl.querySelector('.cat-input');
  if (ci) { ci.focus(); ci.select(); }
}

function go(view, category = '') {
  state.view = view;
  state.category = category;
  state.query = '';
  state.editing = null;
  state.titleEdit = null;
  $('search').value = '';
  draft = null;
  draftProvider = null;
  $('scroll').scrollTop = 0;
  return refresh();
}

sideEl.addEventListener('click', async (e) => {
  const a = e.target.closest('[data-cat-act]');
  if (a) return catAction(a.dataset.catAct, a.dataset.cat);
  const n = e.target.closest('.nav[data-view], .nav[data-cat]');
  if (!n) return;
  if (n.dataset.cat !== undefined) go('all', n.dataset.cat);
  else go(n.dataset.view);
});

async function catAction(act, cat) {
  if (act === 'add') { state.catAdding = true; state.catEdit = null; return renderSide(); }
  if (act === 'rename') { state.catEdit = cat; state.catAdding = false; return renderSide(); }
  if (act === 'del') { state.catConfirmDel = cat; return renderSide(); }
  if (act === 'del-no') { state.catConfirmDel = null; return renderSide(); }
  if (act === 'del-yes') {
    state.catConfirmDel = null;
    try {
      state.settings.categories = await invoke('delete_category', { name: cat });
      if (state.category === cat) return go('all');
      toast(`已删除分类「${cat}」`);
    } catch (err) { toast(String(err), true); }
    return refresh();
  }
}

// 分类输入框：回车保存，Esc 取消，点别处也保存
async function commitCat(input, cancel) {
  if (input.dataset.done) return;
  input.dataset.done = '1';
  const old = input.dataset.old;
  const name = input.value.trim();
  state.catEdit = null;
  state.catAdding = false;
  if (!cancel && name && name !== old) {
    try {
      state.settings.categories = old
        ? await invoke('rename_category', { old, new: name })
        : await invoke('add_category', { name });
      if (old && state.category === old) state.category = name;
    } catch (err) { toast(String(err), true); }
  }
  await refresh();
}
sideEl.addEventListener('keydown', (e) => {
  if (!e.target.classList.contains('cat-input')) return;
  if (e.key === 'Escape') commitCat(e.target, true);
  else if (e.key === 'Enter' && !e.isComposing && e.keyCode !== 229) commitCat(e.target, false);
});
sideEl.addEventListener('focusout', (e) => {
  if (e.target.classList.contains('cat-input')) commitCat(e.target, false);
});

// ---------- 标题 ----------
function renderHead() {
  let title;
  let sub = '';
  if (state.query) { title = `搜索「${esc(state.query)}」`; }
  else if (state.category) { title = `<i class="dot" style="--c:${catColor(catIndex(state.category))}"></i>${esc(state.category)}`; sub = '这个分类下没完成的待办'; }
  else if (state.view === 'settings') { title = '设置'; }
  else if (state.view === 'calendar') { title = '日历'; }
  else { title = VIEW_NAMES[state.view]; sub = SUBTITLE[state.view] ? SUBTITLE[state.view]() : ''; }
  let extra = '';
  if (state.view === 'calendar' && !state.query) {
    const m = state.calMonth || new Date();
    sub = `${m.getFullYear()} 年 ${m.getMonth() + 1} 月`;
    extra = `<div class="spacer"></div><div class="cal-head">
      <button class="btn sm" data-act="cal-today">今天</button>
      <button class="icon-btn" data-act="cal-prev" title="上个月">${icon('chevronLeft')}</button>
      <button class="icon-btn" data-act="cal-next" title="下个月">${icon('chevronRight')}</button></div>`;
  }
  headEl.innerHTML = `<h1>${title}</h1>${sub ? `<span class="sub">${sub}</span>` : ''}${extra}`;
  $('composer').classList.toggle('hidden', state.view === 'settings' || state.view === 'done');
}

// ---------- 列表 ----------
function actBtn(act, ic, title, cls = '') {
  return `<button class="icon-btn sm ${cls}" data-act="${act}" title="${title}">${icon(ic)}</button>`;
}

function row(it, timeOnly = false) {
  const od = isOverdue(it);
  const review = it.needs_review && !it.done;
  const cls = ['item', od ? 'overdue' : '', review ? 'review' : '', it.done ? 'done' : '', state.flashId === it.id ? 'flash' : ''].join(' ');
  let meta = '';
  if (it.done) {
    meta += `<span class="when">${icon('checkCircle')}完成于 ${esc(fmtDone(it.done_at))}</span>`;
  } else if (it.kind === 'none' || !it.due_at) {
    meta += `<button class="when" data-act="edit" title="设置时间">${icon('inbox')}没有时间，点这里设置</button>`;
  } else {
    const when = timeOnly ? fmtTime(it) : fmtWhen(it);
    meta += `<button class="when ${od ? 'red' : review ? 'warn' : ''}" data-act="edit" title="修改时间">${icon('clock')}${esc(when)}${od ? ' · ' + overdueText(it) : ''}</button>`;
    if (review) meta += '<span class="warn-note">请确认时间</span>';
  }
  if (it.category) meta += `<span class="cat"><i class="dot" style="--c:${catColor(catIndex(it.category))}"></i>${esc(it.category)}</span>`;
  if (it.ai_status === 'pending') meta += `<span class="ai">${icon('sparkle')}AI 整理中</span>`;
  else if (it.ai_status === 'failed') meta += '<span class="ai err">AI 整理失败，稍后自动重试</span>';
  if (it.raw.trim() !== it.title.trim() || it.note) {
    meta += `<button class="link" data-act="raw">${state.openRaw.has(it.id) ? '收起原话' : '看原话'}</button>`;
  }
  const title = state.titleEdit === it.id
    ? `<input class="title-input" value="${esc(it.title)}" maxlength="200" />`
    : `<span class="title" data-act="title" title="点击修改标题">${esc(it.title)}</span>${it.pinned && !it.done ? `<span class="pin-mark" title="已置顶">${icon('pin')}</span>` : ''}`;
  const del = state.confirmDel === it.id
    ? '<button class="mini danger" data-act="del">确认删除</button>'
    : actBtn('del', 'trash', '删除', 'danger');
  const acts = it.done
    ? actBtn('reopen', 'undo', '恢复成没完成') + del
    : actBtn('pin', 'pin', it.pinned ? '取消置顶' : '置顶', it.pinned ? 'on' : '') +
      actBtn('tomorrow', 'arrowRight', '推到明天') + actBtn('edit', 'edit', '改时间和分类') + del;
  let h = `<div class="${cls}" data-id="${it.id}">
    <button class="check" data-act="${it.done ? 'reopen' : 'done'}" title="${it.done ? '恢复' : '完成'}">${icon('check')}</button>
    <div class="body"><div>${title}</div><div class="meta">${meta}</div>`;
  if (state.openRaw.has(it.id)) h += `<div class="raw">原话：${esc(it.raw)}${it.note ? '\n补充：' + esc(it.note) : ''}</div>`;
  if (state.editing === it.id) h += editForm(it);
  return h + `</div><div class="acts ${state.confirmDel === it.id ? 'show' : ''}">${acts}</div></div>`;
}

// 已经按天分组时只显示几点
function fmtTime(it) {
  const d = parseDt(it.due_at);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}${it.kind === 'deadline' ? ' 前' : ''}`;
}

function fmtDone(s) {
  if (!s) return '';
  const d = parseDt(s);
  return `${dayLabel(d)} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function quickTimes() {
  const n = new Date();
  const at = (days, h) => { const d = new Date(n.getFullYear(), n.getMonth(), n.getDate() + days, h, 0); return toInputDt(`${ymd(d)} ${pad(h)}:00`); };
  const monday = (8 - n.getDay()) % 7 || 7;
  const list = [];
  if (n.getHours() < 17) list.push(['今天 17:00', at(0, 17)]);
  list.push(['明天 9:00', at(1, 9)], ['后天 9:00', at(2, 9)], ['下周一 9:00', at(monday, 9)]);
  return list;
}

function editForm(it) {
  const cats = ['', ...state.settings.categories];
  const kind = it.kind === 'none' ? 'remind' : it.kind;
  return `<div class="edit">
    <label>时间</label>
    <div><input name="due" type="datetime-local" value="${toInputDt(it.due_at)}" />
      <div class="quick-times" style="margin-top:8px">${quickTimes().map(([l, v]) => `<button class="mini" data-act="qt" data-v="${v}">${l}</button>`).join('')}<button class="mini" data-act="qt" data-v="">不定时间</button></div></div>
    <label>方式</label>
    <select name="kind">
      <option value="remind" ${kind === 'remind' ? 'selected' : ''}>到点提醒</option>
      <option value="deadline" ${kind === 'deadline' ? 'selected' : ''}>截止时间（提前一天提醒）</option>
    </select>
    <label>分类</label>
    <select name="category">${cats.map((c) => `<option value="${esc(c)}" ${c === it.category ? 'selected' : ''}>${c ? esc(c) : '未分类'}</option>`).join('')}</select>
    <div class="btns"><button class="btn sm primary" data-act="save">保存</button><button class="btn sm ghost" data-act="cancel">取消</button></div>
  </div>`;
}

const box = (items, timeOnly = false) => `<div class="box">${items.map((it) => row(it, timeOnly)).join('')}</div>`;
const sec = (label, n, cls = '') => `<div class="sec ${cls}"><span>${esc(label)}</span><span class="n">${n}</span></div>`;

// 按日期分组：已过期 → 各天 → 稍后处理
function byDay(items) {
  const today = new Date();
  const groups = new Map();
  const rank = (it) => {
    if (it.kind === 'none' || !it.due_at) return ['9999', '稍后处理', ''];
    const d = parseDt(it.due_at);
    if (isOverdue(it) && ymd(d) !== ymd(today)) return ['0000', '已过期', 'red'];
    return [ymd(d), dayTitle(d), ''];
  };
  const sorted = items.slice().sort((a, b) => (a.due_at || '9999').localeCompare(b.due_at || '9999'));
  for (const it of sorted) {
    const [key, label, cls] = rank(it);
    if (!groups.has(key)) groups.set(key, { label, cls, items: [] });
    groups.get(key).items.push(it);
  }
  return [...groups.entries()].sort((a, b) => a[0].localeCompare(b[0]))
    .map(([key, g]) => sec(g.label, g.items.length, g.cls) + box(g.items, key !== '0000' && key !== '9999')).join('');
}

function todayGroups(items) {
  const today = ymd(new Date());
  const pinned = items.filter((i) => i.pinned);
  const overdue = items.filter((i) => !i.pinned && i.due_at && i.due_at.slice(0, 10) < today);
  const rest = items.filter((i) => !pinned.includes(i) && !overdue.includes(i));
  let h = '';
  if (pinned.length) h += sec('置顶', pinned.length) + box(pinned);
  if (overdue.length) h += sec('已过期', overdue.length, 'red') + box(overdue);
  if (rest.length) h += (h ? sec('今天', rest.length) : '') + box(rest, true);
  return h;
}

function emptyState() {
  const e = {
    today: ['sun', '今天没有要做的事', '在上面记一条，或在任何地方按快捷键随手记'],
    upcoming: ['upcoming', '还没有排了时间的待办', '记的时候说上时间，比如「下周三给 GB-LC 报价」'],
    later: ['inbox', '稍后处理是空的', '没写时间的待办会放在这里'],
    done: ['checkCircle', '还没有完成的事', ''],
  }[state.query || state.category ? 'x' : state.view] || [state.query ? 'search' : 'layers', state.query ? '没有找到' : '这里是空的', state.query ? '换个关键词试试，比如单号的一部分' : ''];
  return `<div class="empty">${icon(e[0])}<div class="t1">${e[1]}</div><div>${e[2]}</div></div>`;
}

function banners() {
  let h = '';
  if (state.updateMsg) h += `<div class="banner info">${icon('refresh')}<div class="grow">${esc(state.updateMsg)}</div></div>`;
  else if (state.update) {
    h += state.updating
      ? `<div class="banner info">${icon('refresh')}<div class="grow">正在下载新版本，装好后会自动重新打开…</div></div>`
      : `<div class="banner info">${icon('refresh')}<div class="grow">有新版本 ${esc(state.update.version)}。<a data-act="install-update">现在更新</a>${state.update.notes ? `<div class="notes">${esc(state.update.notes)}</div>` : ''}</div></div>`;
  }
  if (state.hotkeyError) h += `<div class="banner">${icon('bell')}<div class="grow">${esc(state.hotkeyError)} <a data-act="go-settings">去设置</a></div></div>`;
  if (!hasKey() && ['today', 'upcoming', 'later'].includes(state.view) && !state.query) {
    h += `<div class="banner">${icon('sparkle')}<div class="grow">还没设置 AI：现在按本地规则识别时间，标题就是原话。<a data-act="go-settings">去设置 AI</a></div></div>`;
  }
  return h;
}

async function renderList() {
  renderHead();
  if (state.view === 'settings') return renderSettings();
  if (state.view === 'calendar' && !state.query) return renderCalendar();
  const view = state.query ? 'search' : state.view;
  const items = await invoke('list_items', { view, category: state.category || null, query: state.query || null });
  let h = banners();
  if (!items.length) h += emptyState();
  else if (view === 'today' && !state.category) h += todayGroups(items);
  else if ((view === 'upcoming' || view === 'all') && !state.query) h += byDay(items);
  else h += box(items);
  listEl.innerHTML = h;
  afterRender();
}

function afterRender() {
  const ti = listEl.querySelector('.title-input');
  if (ti) { ti.focus(); ti.setSelectionRange(ti.value.length, ti.value.length); }
  if (state.flashId) {
    const el = listEl.querySelector(`.item[data-id="${state.flashId}"]`);
    if (el) el.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }
}

async function refresh() {
  if (state.catEdit === null && !state.catAdding) await renderSide();
  renderOnTop();
  // 正在改的时候不刷新，免得输入的内容被冲掉
  if (state.editing !== null || state.titleEdit !== null) return;
  if (state.view === 'settings' && listEl.querySelector('.settings')) return;
  await renderList();
}

// 列表上的各种按钮
document.querySelector('.page').addEventListener('click', async (e) => {
  const btn = e.target.closest('[data-act]');
  if (!btn || state.view === 'settings' && !btn.closest('.item')) return;
  const act = btn.dataset.act;
  if (act === 'go-settings') return go('settings');
  if (act === 'install-update') return installUpdate();
  if (act === 'cal-prev' || act === 'cal-next') {
    const m = state.calMonth;
    state.calMonth = new Date(m.getFullYear(), m.getMonth() + (act === 'cal-prev' ? -1 : 1), 1);
    renderHead();
    return renderCalendar();
  }
  if (act === 'cal-today') { state.calMonth = null; state.calSel = null; await renderCalendar(); return renderHead(); }
  if (act === 'cal-day') { state.calSel = btn.dataset.date; updatePreview(); return renderCalendar(); }
  const itemEl = btn.closest('.item');
  if (!itemEl) return;
  const id = Number(itemEl.dataset.id);
  try {
    if (act === 'done') { await invoke('complete_item', { id }); toast('完成了'); }
    else if (act === 'reopen') await invoke('reopen_item', { id });
    else if (act === 'tomorrow') { await invoke('snooze_item', { id, mode: 'tomorrow' }); toast('已推到明天'); }
    else if (act === 'pin') await invoke('toggle_pin', { id });
    else if (act === 'raw') { state.openRaw.has(id) ? state.openRaw.delete(id) : state.openRaw.add(id); await renderList(); }
    else if (act === 'title') { state.titleEdit = id; state.editing = null; await renderList(); }
    else if (act === 'edit') { state.editing = state.editing === id ? null : id; state.titleEdit = null; await renderList(); }
    else if (act === 'cancel') { state.editing = null; await renderList(); }
    else if (act === 'qt') {
      itemEl.querySelector('[name=due]').value = btn.dataset.v;
    } else if (act === 'del') {
      if (state.confirmDel === id) { state.confirmDel = null; await invoke('delete_item', { id }); toast('已删除'); }
      else {
        state.confirmDel = id;
        await renderList();
        setTimeout(() => { if (state.confirmDel === id) { state.confirmDel = null; renderList(); } }, 4000);
      }
    } else if (act === 'save') {
      const f = itemEl.querySelector('.edit');
      const due = f.querySelector('[name=due]').value;
      const kind = due ? f.querySelector('[name=kind]').value : 'none';
      const title = itemEl.querySelector('.title').textContent;
      await invoke('update_item', { id, title, category: f.querySelector('[name=category]').value, kind, dueAt: due || null });
      state.editing = null;
      state.flashId = id;
      const it = { kind, due_at: due ? due.replace('T', ' ') + ':00' : null };
      toast(due ? `已改到 ${fmtWhen(it)}` : '已放进「稍后处理」');
      await refresh();
      setTimeout(() => { state.flashId = null; }, 2000);
    }
  } catch (err) {
    toast(String(err), true);
  }
});

// 点标题直接改：回车或点别处保存，Esc 取消
async function commitTitle(input, cancel) {
  if (input.dataset.done) return;
  input.dataset.done = '1';
  const id = state.titleEdit;
  state.titleEdit = null;
  const v = input.value.trim();
  const old = input.defaultValue.trim();
  if (!cancel && v && v !== old) {
    try { await invoke('rename_item', { id, title: v }); } catch (err) { toast(String(err), true); }
  }
  await refresh();
}
listEl.addEventListener('keydown', (e) => {
  if (!e.target.classList.contains('title-input')) return;
  if (e.key === 'Escape') commitTitle(e.target, true);
  else if (e.key === 'Enter' && !e.isComposing && e.keyCode !== 229) commitTitle(e.target, false);
});
listEl.addEventListener('focusout', (e) => {
  if (e.target.classList.contains('title-input')) commitTitle(e.target, false);
});

// ---------- 快速记录 ----------
let pvTimer;
async function updatePreview() {
  const v = quick.value.trim();
  if (!v) { previewEl.innerHTML = ''; return; }
  const p = await invoke('preview_item', { raw: v, onDate: state.view === 'calendar' ? state.calSel : null });
  if (quick.value.trim() === v) previewEl.innerHTML = previewText(p);
}
quick.addEventListener('input', () => { clearTimeout(pvTimer); pvTimer = setTimeout(updatePreview, 120); });

quick.addEventListener('keydown', async (e) => {
  if (e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
  const v = quick.value.trim();
  if (!v) return;
  quick.value = '';
  previewEl.innerHTML = '';
  try {
    const it = await invoke('add_item', { raw: v, onDate: state.view === 'calendar' ? state.calSel : null });
    await showNewItem(it);
  } catch (err) {
    quick.value = v;
    toast(String(err), true);
  }
});

// 记完以后跳到这条所在的视图，并高亮一下
async function showNewItem(it) {
  const tv = targetView(it);
  state.flashId = it.id;
  if (state.view === 'calendar' && it.due_at && it.kind !== 'none') {
    const d = parseDt(it.due_at);
    state.calSel = ymd(d);
    state.calMonth = new Date(d.getFullYear(), d.getMonth(), 1);
  } else if (!(state.view === 'all' && !state.category && !state.query)) {
    state.view = tv;
    state.category = '';
    state.query = '';
    $('search').value = '';
  }
  toast(`已记到「${VIEW_NAMES[tv]}」${it.kind !== 'none' && it.due_at ? ' · ' + fmtWhen(it) : ''}`);
  await refresh();
  setTimeout(() => { if (state.flashId === it.id) state.flashId = null; }, 2200);
}

let searchTimer;
$('search').addEventListener('input', (e) => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    state.query = e.target.value.trim();
    if (state.view === 'settings' || state.view === 'calendar') state.view = 'all';
    state.editing = null;
    state.titleEdit = null;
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
  const pname = PROVIDERS.find(([k]) => k === draftProvider)[1];
  const opts = (sel) => PROVIDERS.map(([k, n]) => `<option value="${k}" ${k === sel ? 'selected' : ''}>${n}</option>`).join('');
  const fetched = state.models[draftProvider] || [];
  const cats = state.settings.categories;
  const n = state.counts ? state.counts.categories : {};
  listEl.innerHTML = `<div class="settings">
    <section>
      <h3>${icon('sparkle')}AI 整理</h3>
      <p class="desc">记下的话会交给 AI 整理成标题、分类和时间。每家的 API Key 分开保存，只存在这台电脑上。</p>
      <div class="row"><label>使用</label><select id="s-provider">${opts(draft.provider)}</select></div>
      <div class="row"><label>备用</label><select id="s-fallback"><option value="">不用备用</option>${opts(draft.fallback)}</select></div>
      <p class="help" style="margin:-4px 0 14px 106px">主服务调不通时自动改用备用。</p>
      <div class="tabs">${PROVIDERS.map(([k, nm]) => `<button class="tab ${k === draftProvider ? 'on' : ''}" data-p="${k}">${nm}${draft.providers[k].api_key ? '<i class="ok" title="已填 Key"></i>' : ''}</button>`).join('')}</div>
      <div class="row"><label>API Key</label><input id="s-key" type="password" value="${esc(p.api_key)}" placeholder="粘贴 ${esc(pname)} 的 API Key" /></div>
      <div class="row"><label>模型</label><div class="inline"><input id="s-model" list="s-models" value="${esc(p.model)}" /><button class="btn sm" id="s-fetch">${icon('refresh')}获取模型列表</button></div></div>
      <datalist id="s-models">${fetched.map((m) => `<option value="${esc(m)}"></option>`).join('')}</datalist>
      <div class="row"><label></label><div class="chips">${MODEL_SUGGEST[draftProvider].map(([m, l]) => `<button class="mini ${m === p.model ? 'on' : ''}" data-model="${esc(m)}">${esc(l)}</button>`).join('')}</div></div>
      ${fetched.length ? `<div class="row"><label></label><select id="s-model-pick"><option value="">从 ${esc(pname)} 的 ${fetched.length} 个模型里选…</option>${fetched.map((m) => `<option ${m === p.model ? 'selected' : ''}>${esc(m)}</option>`).join('')}</select></div>` : ''}
      <div id="s-fetch-msg" class="msg" style="margin:-4px 0 8px 106px"></div>
      <details><summary>高级：接口地址</summary><div class="row"><label>接口地址</label><input id="s-url" value="${esc(p.base_url)}" /></div></details>
      <p class="help">申请 Key：<span style="user-select:all">${esc(KEY_LINKS[draftProvider])}</span>（复制到浏览器打开）</p>
      <div style="margin-top:12px"><button class="btn" id="s-test">用例句测试</button></div>
      <div id="s-test-msg" class="msg"></div>
    </section>
    <section>
      <h3>${icon('inbox')}没写时间的待办</h3>
      <p class="desc">比如「L-SLA-261126-FT 得发货了」，没说哪天几点。</p>
      <label class="radio ${!draft.no_time_today ? 'on' : ''}"><input type="radio" name="s-notime" value="later" ${!draft.no_time_today ? 'checked' : ''} /><div><div class="t">放进「稍后处理」，不提醒</div><div class="d">想好时间再设置。</div></div></label>
      <label class="radio ${draft.no_time_today ? 'on' : ''}"><input type="radio" name="s-notime" value="today" ${draft.no_time_today ? 'checked' : ''} /><div><div class="t">今天 17:00 提醒</div><div class="d">过了 17:00 记的，就明天 9:00 提醒。</div></div></label>
    </section>
    <section>
      <h3>${icon('layers')}分类</h3>
      <p class="desc">AI 会从这些分类里选。改名后，已有的待办跟着改；删除后，那些待办变成未分类。也可以在左边栏「分类」旁点 + 添加。</p>
      <div class="cat-list">${cats.map((c, i) => `<div class="cat-row" data-cat="${esc(c)}">
        <i class="dot" style="--c:${catColor(i)}"></i><input class="s-cat" data-old="${esc(c)}" value="${esc(c)}" maxlength="12" />
        <span class="n">${n[c] ? n[c] + ' 条' : ''}</span>
        <button class="icon-btn xs" data-cat-move="-1" title="上移" ${i === 0 ? 'disabled' : ''}>${icon('up')}</button>
        <button class="icon-btn xs" data-cat-move="1" title="下移" ${i === cats.length - 1 ? 'disabled' : ''}>${icon('down')}</button>
        <button class="icon-btn xs danger" data-cat-del title="删除">${icon('trash')}</button></div>`).join('')}
        <div class="cat-row"><i class="dot" style="--c:${catColor(cats.length)}"></i><input id="s-cat-new" placeholder="新分类名，回车添加" maxlength="12" /><button class="btn sm" id="s-cat-add">添加</button></div>
      </div>
      <div id="s-cat-msg" class="msg"></div>
    </section>
    <section>
      <h3>${icon('settings')}快捷键与启动</h3>
      <div class="row"><label>记录快捷键</label><input id="s-hotkey" value="${esc(draft.hotkey)}" /></div>
      <p class="help" style="margin:-4px 0 10px 106px">例如 CommandOrControl+Shift+Space、Alt+Space。CommandOrControl 在 Mac 上是 ⌘，在 Windows 上是 Ctrl。</p>
      <div class="row"><label>开机启动</label><label class="switch-row"><input id="s-auto" type="checkbox" ${draft.autostart ? 'checked' : ''} />开机后自动在后台运行</label></div>
    </section>
    <section>
      <h3>${icon('refresh')}版本与更新</h3>
      <div class="inline"><span>当前版本 <b id="s-version"></b></span><button class="btn sm" id="s-check">检查更新</button></div>
      <div id="s-update-msg" class="msg"></div>
      <p class="help">软件每 6 小时自动检查一次，有新版本会在主窗口顶部提示，点一下就能更新。</p>
    </section>
    <div class="save-bar"><button class="btn primary" id="s-save">保存设置</button><span id="s-save-msg" class="msg"></span></div>
  </div>`;
  fillVersion();
}

async function fillVersion() {
  const v = $('s-version');
  if (v) v.textContent = await invoke('app_version');
}

function readDraft() {
  if (!listEl.querySelector('.settings')) return;
  const p = draft.providers[draftProvider];
  p.api_key = $('s-key').value.trim();
  p.model = $('s-model').value.trim();
  p.base_url = $('s-url').value.trim();
  draft.provider = $('s-provider').value;
  draft.fallback = $('s-fallback').value;
  draft.hotkey = $('s-hotkey').value.trim();
  draft.autostart = $('s-auto').checked;
  draft.no_time_today = listEl.querySelector('[name=s-notime]:checked').value === 'today';
}

function setMsg(id, text, cls = '') {
  const m = $(id);
  if (m) { m.className = 'msg ' + cls; m.textContent = text; }
}

async function catChanged(p) {
  try {
    state.settings.categories = await p;
    readDraft();
    await renderSide();
    renderSettings();
  } catch (err) {
    setMsg('s-cat-msg', String(err), 'err');
  }
}

listEl.addEventListener('click', async (e) => {
  if (state.view !== 'settings') return;
  const t = e.target.closest('button, [data-p]') || e.target;
  if (t.dataset.p) { readDraft(); draftProvider = t.dataset.p; return renderSettings(); }
  if (t.dataset.model) { readDraft(); draft.providers[draftProvider].model = t.dataset.model; return renderSettings(); }
  const catRow = t.closest('.cat-row[data-cat]');
  if (catRow && t.dataset.catMove) return catChanged(invoke('move_category', { name: catRow.dataset.cat, delta: Number(t.dataset.catMove) }));
  if (catRow && t.dataset.catDel !== undefined) {
    if (t.dataset.confirm) return catChanged(invoke('delete_category', { name: catRow.dataset.cat }));
    t.dataset.confirm = '1';
    t.outerHTML = `<button class="mini danger" data-cat-del data-confirm="1">确认删除</button>`;
    return;
  }
  if (t.id === 's-cat-add') {
    const v = $('s-cat-new').value.trim();
    if (v) return catChanged(invoke('add_category', { name: v }));
    return;
  }
  if (t.id === 's-fetch') {
    readDraft();
    setMsg('s-fetch-msg', '正在获取…');
    try {
      const ids = await invoke('list_models', { cfg: draft.providers[draftProvider] });
      state.models[draftProvider] = ids;
      renderSettings();
      setMsg('s-fetch-msg', ids.length ? `找到 ${ids.length} 个模型，在上面的下拉框里选。` : '没有取到模型。', ids.length ? 'ok' : 'err');
    } catch (err) { setMsg('s-fetch-msg', String(err), 'err'); }
    return;
  }
  if (t.id === 's-check') {
    setMsg('s-update-msg', '检查中…');
    try {
      const u = await invoke('check_update');
      state.update = u;
      if (u) { const m = $('s-update-msg'); m.className = 'msg ok'; m.innerHTML = `有新版本 ${esc(u.version)}。<a data-act="install-update">现在更新</a>`; }
      else setMsg('s-update-msg', '已经是最新版本。');
    } catch (err) { setMsg('s-update-msg', String(err), 'err'); }
    return;
  }
  if (e.target.closest('[data-act="install-update"]')) return installUpdate();
  if (t.id === 's-test') {
    readDraft();
    setMsg('s-test-msg', '测试中…');
    try { setMsg('s-test-msg', await invoke('test_ai', { cfg: draft.providers[draftProvider] }), 'ok'); }
    catch (err) { setMsg('s-test-msg', '不能用：' + err, 'err'); }
    return;
  }
  if (t.id === 's-save') {
    readDraft();
    try {
      await invoke('save_settings', { s: draft });
      state.settings = await invoke('get_settings');
      state.hotkeyError = await invoke('hotkey_error');
      draft = null;
      renderSettings();
      await renderSide();
      setMsg('s-save-msg', '已保存', 'ok');
    } catch (err) { setMsg('s-save-msg', String(err), 'err'); }
  }
});

listEl.addEventListener('change', (e) => {
  if (state.view !== 'settings') return;
  const t = e.target;
  if (t.id === 's-provider') { readDraft(); draftProvider = draft.provider; renderSettings(); }
  else if (t.id === 's-model-pick' && t.value) { $('s-model').value = t.value; }
  else if (t.name === 's-notime') { readDraft(); renderSettings(); }
  else if (t.classList.contains('s-cat')) {
    const v = t.value.trim();
    if (v && v !== t.dataset.old) catChanged(invoke('rename_category', { old: t.dataset.old, new: v }));
    else t.value = t.dataset.old;
  }
});
listEl.addEventListener('keydown', (e) => {
  if (state.view !== 'settings' || e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
  if (e.target.id === 's-cat-new' && e.target.value.trim()) catChanged(invoke('add_category', { name: e.target.value.trim() }));
  else if (e.target.classList.contains('s-cat')) e.target.blur();
});

// ---------- 日历 ----------
async function renderCalendar() {
  const today = new Date();
  if (!state.calMonth) state.calMonth = new Date(today.getFullYear(), today.getMonth(), 1);
  if (!state.calSel) state.calSel = ymd(today);
  const m = state.calMonth;
  // 从这个月 1 号所在那周的周一开始，画 6 周
  const start = new Date(m.getFullYear(), m.getMonth(), 1 - ((m.getDay() + 6) % 7));
  const end = new Date(start.getFullYear(), start.getMonth(), start.getDate() + 42);
  const items = await invoke('list_range', { start: ymd(start), end: ymd(end) });
  const byDate = {};
  for (const it of items) (byDate[it.due_at.slice(0, 10)] ||= []).push(it);

  let h = banners() + '<div class="cal">' + ['一', '二', '三', '四', '五', '六', '日'].map((w) => `<div class="cal-wd">周${w}</div>`).join('');
  for (let i = 0; i < 42; i++) {
    const d = new Date(start.getFullYear(), start.getMonth(), start.getDate() + i);
    const key = ymd(d);
    const list = byDate[key] || [];
    const cls = ['cal-day', d.getMonth() !== m.getMonth() ? 'other' : '', key === ymd(today) ? 'today' : '', key === state.calSel ? 'sel' : ''].join(' ');
    const chips = list.slice(0, 3).map((it) => {
      const c = it.done ? 'done' : isOverdue(it) ? 'overdue' : it.needs_review ? 'review' : '';
      return `<div class="chip ${c}" title="${esc(it.title)}">${esc(it.title)}</div>`;
    }).join('');
    const more = list.length > 3 ? `<div class="more">还有 ${list.length - 3} 件</div>` : '';
    h += `<div class="${cls}" data-act="cal-day" data-date="${key}"><div class="num">${d.getDate()}</div>${chips}${more}</div>`;
  }
  h += '</div>';
  const sel = parseDt(state.calSel + ' 00:00:00');
  const dayItems = (byDate[state.calSel] || []).slice().sort((a, b) => a.done - b.done);
  h += sec(dayTitle(sel), dayItems.length ? `${dayItems.length} 件 · 在上面记一条会记在这天` : '在上面记一条会记在这天');
  h += dayItems.length ? box(dayItems, true) : '<div class="empty" style="padding:20px 0">这天没有待办</div>';
  listEl.innerHTML = h;
  afterRender();
}

// ---------- 主窗口置顶 ----------
function renderOnTop() {
  const b = $('ontop');
  const on = !!(state.settings && state.settings.main_on_top);
  b.classList.toggle('on', on);
  b.title = on ? '已固定在最前，点一下取消' : '固定在最前：让这个窗口一直显示在其他窗口上面';
  b.innerHTML = icon('pin');
}

$('ontop').addEventListener('click', async () => {
  const on = !state.settings.main_on_top;
  await invoke('set_main_on_top', { on });
  state.settings = await invoke('get_settings');
  renderOnTop();
  toast(on ? '窗口已固定在最前' : '已取消固定');
});

// ---------- 自动更新 ----------
async function installUpdate() {
  if (state.updating) return;
  state.updating = true;
  await renderList();
  try {
    const msg = await invoke('install_update');
    if (msg) {
      state.updating = false;
      state.updateMsg = msg;
      await renderList();
    }
  } catch (err) {
    state.updating = false;
    await renderList();
    toast(String(err), true);
  }
}

async function init() {
  // 后台还没准备好时重试几次，不让整个页面空白
  for (let i = 0; ; i++) {
    try {
      state.settings = await invoke('get_settings');
      break;
    } catch (err) {
      if (i >= 30) throw err;
      await new Promise((r) => setTimeout(r, 200));
    }
  }
  state.update = await invoke('pending_update');
  state.hotkeyError = await invoke('hotkey_error');
  // 先挂上监听再显示，免得中间新记的待办没刷新出来
  await listen('items-changed', refresh);
  await listen('update-available', (e) => { state.update = e.payload; refresh(); });
  await refresh();
  setInterval(refresh, 60000);
  window.__qnReady = true;
}
init();
