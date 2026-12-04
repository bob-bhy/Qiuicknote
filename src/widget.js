// 桌面小窗：今天要做的事 + 在小窗里记的，能打勾、能取消，能直接记一条（不用快捷键）。
// 可以收成一条竖边，可以换颜色、调透明度。
const { invoke } = window.__TAURI__.core;
const { listen, emit } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const inp = $('wg-inp');
const pv = $('wg-pv');
const listEl = $('wg-list');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let onTop = false;
let folded = false;
let pvTimer = null;
let msgTimer = null;
let renderSeq = 0;

// 小窗底色：[值, 名字, 色块颜色]
const WG_COLORS = [
  ['', '跟随主题', 'linear-gradient(135deg, #ffffff 50%, #222327 50%)'],
  ['yellow', '便签黄', '#fff4a8'],
  ['green', '薄荷绿', '#d6f5e2'],
  ['blue', '天空蓝', '#dbeafe'],
  ['pink', '樱花粉', '#fde2ec'],
  ['purple', '薰衣草', '#e9e1ff'],
  ['dark', '夜黑', '#1c1d21'],
];

$('wg-look').innerHTML = icon('palette');
$('wg-open').innerHTML = icon('external');
$('wg-fold').innerHTML = icon('fold');
$('wg-close').innerHTML = icon('x');
$('wg-swatches').innerHTML = WG_COLORS.map(([v, name, bg]) =>
  `<button class="wg-sw" data-c="${v}" title="${name}" style="background:${bg}"></button>`).join('');

// 在小窗里记的（id），不管有没有写时间都显示在小窗里，直到做完
const ADDED_KEY = 'qn-widget-added';
function addedIds() {
  try { return (JSON.parse(localStorage.getItem(ADDED_KEY)) || []).filter(Number.isInteger); } catch (e) { return []; }
}
function setAdded(ids) { localStorage.setItem(ADDED_KEY, JSON.stringify(ids.slice(-200))); }

function whenText(it) {
  if (it.kind === 'none' || !it.due_at) return it.pinned ? '置顶' : '没定时间';
  if (isOverdue(it)) return overdueText(it);
  const d = parseDt(it.due_at);
  const today = ymd(new Date()) === ymd(d);
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  return (today ? hm : `${d.getMonth() + 1}月${d.getDate()}日 ${hm}`) + (it.kind === 'deadline' ? ' 前' : '');
}

function applyWidgetLook(s) {
  const c = s.widget_color || '';
  if (c) document.body.dataset.wgc = c;
  else delete document.body.dataset.wgc;
  const op = Math.max(30, Math.min(100, s.widget_opacity || 100));
  document.body.style.setProperty('--wg-a', String(op / 100));
  $('wg-op').value = op;
  $('wg-op-v').textContent = op + '%';
  for (const b of document.querySelectorAll('.wg-sw')) b.classList.toggle('on', b.dataset.c === c);
}

// 小窗里直接改：单击标题或双击这一行，就地改标题；下面一排可以顺手改时间
let editId = null;
const ITEMS = new Map();

function quickDue() {
  const n = new Date();
  const at = (days, h) => { const d = new Date(n.getFullYear(), n.getMonth(), n.getDate() + days, h, 0); return `${ymd(d)}T${pad(h)}:00`; };
  const monday = (8 - n.getDay()) % 7 || 7;
  const list = [];
  if (n.getHours() < 17) list.push(['今天 17:00', at(0, 17)]);
  list.push(['明天 9:00', at(1, 9)], ['下周一 9:00', at(monday, 9)], ['不定时间', '']);
  return list;
}

function rowHtml(it) {
  ITEMS.set(it.id, it);
  if (editId === it.id) {
    return `<div class="wg-it editing ${it.done ? 'done' : ''}" data-id="${it.id}">
      <button class="check" data-act="${it.done ? 'undone' : 'done'}" title="${it.done ? '取消打勾（还没做完）' : '做完了'}">${icon('check')}</button>
      <div class="wg-ed">
        <input class="wg-ti" value="${esc(it.title)}" maxlength="200" spellcheck="false" />
        ${it.done ? '' : `<div class="wg-qt">${quickDue().map(([l, v]) => `<button class="mini" data-act="due" data-v="${v}">${l}</button>`).join('')}</div>`}
        <div class="wg-tip">回车保存 · Esc 取消</div>
      </div>
    </div>`;
  }
  const acts = (it.done ? '' : `<button class="icon-btn xs" data-act="tomorrow" title="推到明天">${icon('arrowRight')}</button>`) +
    `<button class="icon-btn xs" data-act="open" title="在随手记里打开（备注、子任务等）">${icon('external')}</button>`;
  if (it.done) {
    return `<div class="wg-it done" data-id="${it.id}" title="双击修改">
      <button class="check" data-act="undone" title="取消打勾（还没做完）">${icon('check')}</button>
      <div class="wg-t" data-act="edit" title="点一下修改标题">${esc(it.title)}</div>
      <span class="wg-acts">${acts}</span>
    </div>`;
  }
  const od = isOverdue(it);
  const w = whenText(it);
  return `<div class="wg-it ${od ? 'overdue' : ''}" data-id="${it.id}" title="双击修改">
    <button class="check" data-act="done" title="做完了">${icon('check')}</button>
    <div class="wg-t" data-act="edit" title="点一下修改标题">${esc(it.title)}</div>
    <span class="wg-w ${od ? 'od' : ''} ${it.kind === 'none' || !it.due_at ? 'nt' : ''}">${esc(w)}</span>
    <span class="wg-acts">${acts}</span>
  </div>`;
}

function startEdit(row) {
  if (!row || row.classList.contains('completing') || row.classList.contains('reopening')) return;
  const id = Number(row.dataset.id);
  if (editId === id) return;
  editId = id;
  const it = ITEMS.get(id);
  if (!it) { editId = null; return; }
  const tmp = document.createElement('div');
  tmp.innerHTML = rowHtml(it);
  const nr = tmp.firstElementChild;
  row.replaceWith(nr);
  const ti = nr.querySelector('.wg-ti');
  ti.focus();
  ti.setSelectionRange(ti.value.length, ti.value.length);
}

// 保存标题（due 不是 undefined 时一起改时间）；cancel 只退出
async function endEdit(cancel, due) {
  if (editId === null) return;
  const id = editId;
  const row = listEl.querySelector(`.wg-it[data-id="${id}"]`);
  const ti = row && row.querySelector('.wg-ti');
  const it = ITEMS.get(id);
  editId = null;
  const v = ti ? ti.value.trim() : '';
  try {
    if (!cancel && it) {
      const title = v || it.title;
      if (due !== undefined) {
        const kind = !due ? 'none' : it.kind === 'none' ? 'remind' : it.kind;
        await invoke('update_item', { id, title, category: it.category, kind, dueAt: due || null, repeat: due ? null : '' });
        flashMsg(`${icon('check')}<span>${due ? '改到 ' + esc(fmtWhen({ kind, due_at: due.replace('T', ' ') + ':00' })) : '已改成不定时间'}</span>`, 'ok');
      } else if (v && v !== it.title) {
        await invoke('rename_item', { id, title: v });
        flashMsg(`${icon('check')}<span>改好了</span>`, 'ok');
      }
    }
  } catch (e) {
    flashMsg(esc('没改成：' + e), 'err');
  }
  await render();
}

listEl.addEventListener('keydown', (e) => {
  if (!e.target.classList.contains('wg-ti')) return;
  if (e.key === 'Escape') { e.preventDefault(); endEdit(true); }
  else if (e.key === 'Enter' && !e.isComposing && e.keyCode !== 229) { e.preventDefault(); endEdit(false); }
});
listEl.addEventListener('focusout', (e) => {
  if (!e.target.classList.contains('wg-ti')) return;
  // 点的是下面的改时间按钮：交给按钮
  if (e.relatedTarget && e.relatedTarget.closest && e.relatedTarget.closest('.wg-qt')) return;
  endEdit(false);
});
// 改时间的按钮：按下时别让输入框先失去焦点
listEl.addEventListener('mousedown', (e) => {
  if (e.target.closest('.wg-qt [data-act="due"]')) e.preventDefault();
});
// 双击这一行任何地方（勾和小按钮除外）都能改
listEl.addEventListener('dblclick', (e) => {
  if (e.target.closest('button, input')) return;
  const row = e.target.closest('.wg-it');
  if (!row || row.classList.contains('editing')) return;
  window.getSelection().removeAllRanges();
  startEdit(row);
});

async function render() {
  // 正在改的时候不重画，免得输入的内容被冲掉；改完再画
  if (editId !== null) return;
  const seq = ++renderSeq;
  const added = addedIds();
  const [items, upcoming, s] = await Promise.all([
    invoke('widget_items', { extra: added }),
    invoke('list_items', { view: 'upcoming', category: null, query: null }),
    invoke('get_settings'),
  ]);
  if (seq !== renderSeq || editId !== null) return;
  ITEMS.clear();
  // 做完很久的、删掉的就不用再记着了
  const shown = new Set(items.map((i) => i.id));
  const keep = added.filter((id) => shown.has(id));
  if (keep.length !== added.length) setAdded(keep);

  onTop = !!s.widget_top;
  folded = !!s.widget_folded;
  document.body.classList.toggle('folded', folded);
  applyWidgetLook(s);
  $('wg-pin').innerHTML = icon('pin');
  $('wg-pin').classList.toggle('on', onTop);
  $('wg-pin').title = onTop ? '已钉在最前面，点一下取消' : '钉在最前面';
  const d = new Date();
  $('wg-title').innerHTML = `<b>今天</b><span class="muted">${d.getMonth() + 1}月${d.getDate()}日 ${WD[d.getDay()]}</span>`;

  const todo = items.filter((i) => !i.done);
  const done = items.filter((i) => i.done);
  $('wg-bar-n').textContent = todo.length ? String(todo.length) : '';
  $('wg-bar').title = `${todo.length ? `还有 ${todo.length} 件没做 · ` : ''}点一下展开小窗，按住可以拖动`;
  let html = '';
  if (!todo.length) {
    html += `<div class="wg-empty">${icon('checkCircle')}<div>${done.length ? `今天做完 ${done.length} 件了` : '今天没有要做的事'}</div></div>`;
  } else {
    html += todo.map(rowHtml).join('');
  }
  if (done.length) {
    html += `<div class="wg-sec">做完了 ${done.length} 件<span class="muted">· 点勾可以取消</span></div>`;
    html += done.map(rowHtml).join('');
  }
  listEl.innerHTML = html;

  const tomorrow = ymd(startOfTomorrow());
  const nTomorrow = upcoming.filter((it) => it.due_at && it.due_at.startsWith(tomorrow) && !shown.has(it.id)).length;
  $('wg-foot').innerHTML = nTomorrow ? `明天还有 ${nTomorrow} 件` : '';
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
  if (inp.value.trim() !== v) return;
  pv.innerHTML = p.kind === 'none' || !p.due_at
    ? `${icon('inbox')}<span>没写时间，记在小窗里，不提醒</span>`
    : previewText(p);
  pv.className = 'wg-pv';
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
    setAdded([...addedIds().filter((id) => id !== it.id), it.id]);
    flashMsg(`${icon('check')}<span>记下了${it.kind !== 'none' && it.due_at ? ' · ' + esc(fmtWhen(it)) + ' 提醒' : ''}</span>`, 'ok');
    await render();
    const row = listEl.querySelector(`.wg-it[data-id="${it.id}"]`);
    if (row) {
      row.classList.add('flip-in');
      row.scrollIntoView({ block: 'nearest' });
    }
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
  await sleep(380);
  await invoke('complete_item', { id });
  await render();
}

async function uncomplete(row) {
  const id = Number(row.dataset.id);
  row.classList.add('reopening');
  await sleep(200);
  await invoke('reopen_item', { id });
  await render();
  const back = listEl.querySelector(`.wg-it[data-id="${id}"]`);
  if (back) back.classList.add('flip-in');
}

document.addEventListener('click', async (e) => {
  if (!$('wg-pop').hidden && !e.target.closest('#wg-pop, #wg-look')) $('wg-pop').hidden = true;
  const t = e.target.closest('[data-act]');
  if (!t) return;
  const act = t.dataset.act;
  if (act === 'done') return complete(t.closest('.wg-it'));
  if (act === 'undone') return uncomplete(t.closest('.wg-it'));
  const row = t.closest('.wg-it');
  if (act === 'open') return invoke('open_item', { id: Number(row.dataset.id) });
  if (act === 'edit') return startEdit(row);
  if (act === 'due') return endEdit(false, t.dataset.v);
  if (act === 'tomorrow') {
    row.classList.add('reopening');
    try { await invoke('snooze_item', { id: Number(row.dataset.id), mode: 'tomorrow' }); flashMsg(`${icon('check')}<span>已推到明天</span>`, 'ok'); } catch (err) { flashMsg(esc(String(err)), 'err'); }
    return render();
  }
});

$('wg-pin').addEventListener('click', () => invoke('widget_set', { on: null, top: !onTop }));
$('wg-open').addEventListener('click', () => invoke('open_main'));
$('wg-close').addEventListener('click', () => invoke('widget_set', { on: false, top: null }));

// ---------- 换颜色、透明度 ----------
$('wg-look').addEventListener('click', () => { $('wg-pop').hidden = !$('wg-pop').hidden; });
$('wg-swatches').addEventListener('click', (e) => {
  const b = e.target.closest('.wg-sw');
  if (!b) return;
  document.body.dataset.wgc = b.dataset.c;
  invoke('widget_look', { color: b.dataset.c, opacity: null });
});
$('wg-op').addEventListener('input', () => {
  const v = Number($('wg-op').value);
  document.body.style.setProperty('--wg-a', String(v / 100));
  $('wg-op-v').textContent = v + '%';
});
$('wg-op').addEventListener('change', () => invoke('widget_look', { color: null, opacity: Number($('wg-op').value) }));

// ---------- 收成竖边 / 展开 ----------
async function setFold(v) {
  $('wg-pop').hidden = true;
  if (v) document.body.classList.add('folded');
  await invoke('widget_fold', { fold: v });
  if (!v) document.body.classList.remove('folded');
}
$('wg-fold').addEventListener('click', () => setFold(true));
// 竖边：点一下展开；按住拖一点就是挪位置
const bar = $('wg-bar');
let press = null;
bar.addEventListener('mousedown', (e) => {
  if (e.button !== 0) return;
  press = { x: e.screenX, y: e.screenY };
});
bar.addEventListener('mousemove', (e) => {
  if (!press || !(e.buttons & 1)) return;
  if (Math.abs(e.screenX - press.x) + Math.abs(e.screenY - press.y) > 4) {
    press = null;
    window.__TAURI__.window.getCurrentWindow().startDragging();
  }
});
bar.addEventListener('mouseup', () => {
  if (!press) return;
  press = null;
  setFold(false);
});
bar.addEventListener('mouseleave', () => { press = null; });

listen('items-changed', render);
listen('settings-changed', render);
// 过了零点、过期时间要跟着变
setInterval(render, 60000);
// 报个平安：后台很久没收到（网页进程崩了、窗口整个变透明）就重新载入小窗
const alive = () => invoke('widget_alive').catch(() => {});
alive();
setInterval(alive, 20000);
render();

// 自检：主窗口发来要做的动作，在这个窗口里真的输入、打勾、取消，再把结果发回去
async function typeAndSave(raw) {
  inp.focus();
  inp.value = raw;
  inp.dispatchEvent(new Event('input'));
  await sleep(300);
  const preview = pv.textContent;
  inp.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  return preview;
}
async function findRow(text, done) {
  for (let i = 0; i < 25; i++) {
    const row = [...listEl.querySelectorAll('.wg-it')].find((r) => r.textContent.includes(text) && r.classList.contains('done') === done);
    if (row) return row;
    await sleep(200);
  }
  throw new Error(`小窗里没出现${done ? '打了勾的' : ''}「${text}」：` + listEl.textContent.slice(0, 120));
}
listen('widget-selftest', async (e) => {
  const out = { ok: true, log: [] };
  try {
    const p = e.payload;
    out.log.push('预览：' + (await typeAndSave(p.raw)));
    let row = await findRow(p.find, false);
    if (inp.value) throw new Error('记完输入框没清空');
    out.id = Number(row.dataset.id);
    // 没写时间的：也要马上显示在小窗里
    out.log.push('预览：' + (await typeAndSave(p.raw2)));
    const row2 = await findRow(p.find2, false);
    out.id2 = Number(row2.dataset.id);
    if (!row2.querySelector('.wg-w').textContent.includes('没定时间')) throw new Error('没写时间的没标「没定时间」');
    // 直接在小窗里改：双击这一行 → 改标题回车保存
    row = await findRow(p.find2, false);
    row.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    let ti = listEl.querySelector('.wg-ti');
    if (!ti) throw new Error('双击后没出现输入框');
    ti.value = p.find2 + ' 改过了';
    ti.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    row = await findRow(p.find2 + ' 改过了', false);
    // 单击标题 → 点「明天 9:00」改时间
    row.querySelector('.wg-t').click();
    ti = listEl.querySelector('.wg-ti');
    if (!ti) throw new Error('单击标题没出现输入框');
    const qb = [...listEl.querySelectorAll('.wg-qt [data-act="due"]')].find((b) => b.textContent.includes('明天'));
    qb.click();
    for (let i = 0; i < 25; i++) {
      const r = [...listEl.querySelectorAll('.wg-it')].find((x) => x.textContent.includes(p.find2));
      if (!listEl.querySelector('.wg-ti') && r && !r.querySelector('.wg-w').textContent.includes('没定时间')) break;
      await sleep(200);
    }
    out.log.push('改后：' + [...listEl.querySelectorAll('.wg-it')].map((x) => x.textContent.replace(/\s+/g, ' ').trim()).find((t) => t.includes(p.find2)));
    if (listEl.querySelector('.wg-ti')) throw new Error('改完输入框没关掉');
    // 打勾：留在小窗里，变成打了勾的（列表重画过，重新找这一行）
    row = await findRow(p.find, false);
    row.querySelector('[data-act="done"]').click();
    row = await findRow(p.find, true);
    // 取消打勾：回到没做完
    row.querySelector('[data-act="undone"]').click();
    row = await findRow(p.find, false);
    // 再打勾（主窗口那边检查记成了完成）
    row.querySelector('[data-act="done"]').click();
    row = await findRow(p.find, true);
    out.log.push('列表：' + listEl.textContent.replace(/\s+/g, ' ').trim().slice(0, 80));
    // 换颜色、透明度
    await invoke('widget_look', { color: 'yellow', opacity: 70 });
    await sleep(500);
    if (document.body.dataset.wgc !== 'yellow') throw new Error('颜色没换上');
    const bg = getComputedStyle($('wg')).backgroundColor;
    if (!/0\.7\)$/.test(bg)) throw new Error('透明度没生效：' + bg);
    out.log.push('底色：' + bg);
    await invoke('widget_look', { color: '', opacity: 100 });
    if (window.__qnErrors.length) throw new Error('小窗页面出错：' + window.__qnErrors.join(' | '));
  } catch (err) {
    out.ok = false;
    out.log.push(String(err));
  }
  emit('widget-selftest-result', out);
});

// 不弹浏览器的右键菜单（输入框里保留剪切、复制、粘贴）
document.addEventListener('contextmenu', (e) => { if (!(e.target.closest && e.target.closest('input, textarea'))) e.preventDefault(); });
