// 桌面小窗：今天要做的事，能打勾，能直接记一条（不用快捷键）
const { invoke } = window.__TAURI__.core;
const { listen, emit } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const inp = $('wg-inp');
const pv = $('wg-pv');
const listEl = $('wg-list');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let onTop = false;
// 刚打勾的那一条：底下显示「撤销」
let undo = null;
let undoTimer = null;
let pvTimer = null;
let msgTimer = null;

$('wg-open').innerHTML = icon('external');
$('wg-close').innerHTML = icon('x');

function whenText(it) {
  if (it.kind === 'none' || !it.due_at) return it.pinned ? '置顶' : '';
  if (isOverdue(it)) return overdueText(it);
  const d = parseDt(it.due_at);
  const today = ymd(new Date()) === ymd(d);
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  return (today ? hm : `${d.getMonth() + 1}月${d.getDate()}日 ${hm}`) + (it.kind === 'deadline' ? ' 前' : '');
}

async function render() {
  const [items, upcoming, counts, s] = await Promise.all([
    invoke('list_items', { view: 'today', category: null, query: null }),
    invoke('list_items', { view: 'upcoming', category: null, query: null }),
    invoke('counts'),
    invoke('get_settings'),
  ]);
  onTop = !!s.widget_top;
  $('wg-pin').innerHTML = icon('pin');
  $('wg-pin').classList.toggle('on', onTop);
  $('wg-pin').title = onTop ? '已钉在最前面，点一下取消' : '钉在最前面';
  const d = new Date();
  $('wg-title').innerHTML = `<b>今天</b><span class="muted">${d.getMonth() + 1}月${d.getDate()}日 ${WD[d.getDay()]}</span>`;
  const tomorrow = ymd(startOfTomorrow());
  const nTomorrow = upcoming.filter((it) => it.due_at && it.due_at.startsWith(tomorrow)).length;
  if (!items.length) {
    listEl.innerHTML = `<div class="wg-empty">${icon('checkCircle')}<div>${counts.done_today ? `今天做完 ${counts.done_today} 件了` : '今天没有要做的事'}</div></div>`;
  } else {
    listEl.innerHTML = items.map((it) => {
      const od = isOverdue(it);
      return `<div class="wg-it ${od ? 'overdue' : ''}" data-id="${it.id}">
        <button class="check" data-act="done" title="做完了">${icon('check')}</button>
        <div class="wg-t" data-act="open" title="在随手记里打开">${esc(it.title)}</div>
        <span class="wg-w ${od ? 'od' : ''}">${esc(whenText(it))}</span>
      </div>`;
    }).join('');
  }
  const foot = [];
  if (undo) foot.push(`<span class="ok-text">${icon('check')}做完了</span><a data-act="undo">撤销</a>`);
  else {
    if (counts.done_today) foot.push(`今天做完 ${counts.done_today} 件`);
    if (nTomorrow) foot.push(`明天 ${nTomorrow} 件`);
  }
  $('wg-foot').innerHTML = foot.join('<span class="dot-sep">·</span>');
  window.__wgReady = true;
}

function flashMsg(html, cls = '') {
  pv.innerHTML = html;
  pv.className = 'wg-pv ' + cls;
  clearTimeout(msgTimer);
  msgTimer = setTimeout(() => { if (!inp.value.trim()) { pv.innerHTML = ''; pv.className = 'wg-pv'; } }, 2200);
}

async function updatePreview() {
  const v = inp.value.trim();
  if (!v) { pv.innerHTML = ''; pv.className = 'wg-pv'; return; }
  const p = await invoke('preview_item', { raw: v, onDate: null });
  if (inp.value.trim() === v) { pv.innerHTML = previewText(p); pv.className = 'wg-pv'; }
}

inp.addEventListener('input', () => {
  clearTimeout(pvTimer);
  pvTimer = setTimeout(updatePreview, 120);
});

async function save() {
  const v = inp.value.trim();
  if (!v) return;
  inp.value = '';
  try {
    const it = await invoke('add_item', { raw: v, onDate: null });
    flashMsg(`${icon('check')}<span>已记到「${VIEW_NAMES[targetView(it)]}」${it.kind !== 'none' && it.due_at ? ' · ' + esc(fmtWhen(it)) : ''}</span>`, 'ok');
    await render();
    const row = listEl.querySelector(`.wg-it[data-id="${it.id}"]`);
    if (row) row.classList.add('flip-in');
    return it;
  } catch (e) {
    inp.value = v;
    flashMsg(esc('没记上：' + e), 'err');
  }
}

inp.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') { inp.value = ''; updatePreview(); inp.blur(); return; }
  // 中文输入法选字时按的回车不算保存
  if (e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
  e.preventDefault();
  save();
});

async function complete(row) {
  const id = Number(row.dataset.id);
  row.classList.add('completing');
  await sleep(420);
  await invoke('complete_item', { id });
  undo = id;
  clearTimeout(undoTimer);
  undoTimer = setTimeout(() => { undo = null; render(); }, 5000);
  await render();
}

document.addEventListener('click', async (e) => {
  const t = e.target.closest('[data-act]');
  if (!t) return;
  const act = t.dataset.act;
  if (act === 'done') return complete(t.closest('.wg-it'));
  if (act === 'open') return invoke('open_item', { id: Number(t.closest('.wg-it').dataset.id) });
  if (act === 'undo' && undo) {
    const id = undo;
    undo = null;
    clearTimeout(undoTimer);
    await invoke('reopen_item', { id });
    return render();
  }
});

$('wg-pin').addEventListener('click', () => invoke('widget_set', { on: null, top: !onTop }));
$('wg-open').addEventListener('click', () => invoke('open_main'));
$('wg-close').addEventListener('click', () => invoke('widget_set', { on: false, top: null }));

listen('items-changed', render);
listen('settings-changed', render);
// 过了零点、过期时间要跟着变
setInterval(render, 60000);
render();

// 自检：主窗口发来要做的动作，在这个窗口里真的输入、打勾，再把结果发回去
listen('widget-selftest', async (e) => {
  const out = { ok: true, log: [] };
  try {
    const raw = e.payload.raw;
    inp.focus();
    inp.value = raw;
    inp.dispatchEvent(new Event('input'));
    await sleep(300);
    out.log.push('预览：' + pv.textContent);
    inp.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    let row = null;
    for (let i = 0; i < 25 && !row; i++) {
      await sleep(200);
      row = [...listEl.querySelectorAll('.wg-it')].find((r) => r.textContent.includes(e.payload.find));
    }
    if (!row) throw new Error('小窗里没出现刚记的：' + listEl.textContent.slice(0, 80));
    if (inp.value) throw new Error('记完输入框没清空');
    out.id = Number(row.dataset.id);
    row.querySelector('[data-act="done"]').click();
    await sleep(1200);
    if (listEl.querySelector(`.wg-it[data-id="${out.id}"]`)) throw new Error('打勾以后还在列表里');
    if (!$('wg-foot').querySelector('[data-act="undo"]')) throw new Error('没有「撤销」');
    out.log.push('底下：' + $('wg-foot').textContent);
    if (window.__qnErrors.length) throw new Error('小窗页面出错：' + window.__qnErrors.join(' | '));
  } catch (err) {
    out.ok = false;
    out.log.push(String(err));
  }
  emit('widget-selftest-result', out);
});
