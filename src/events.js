// 日历上自己加的事件、节日（0.27.0）：比如「去旅游」跨好几天、「妈妈生日」每年都有。
// 不是待办：不提醒、不用打勾，只在日历上用鲜艳的颜色标出来；未来 7 天里那天的标题后面也会标。

// 可选的颜色：[值, 名字]。也可以点最后的「自选」挑任意颜色
const EV_COLORS = [
  ['#FF3B30', '红'], ['#FF9500', '橙'], ['#FFCC00', '黄'], ['#34C759', '绿'],
  ['#00C7BE', '青'], ['#007AFF', '蓝'], ['#AF52DE', '紫'], ['#FF2D55', '粉'],
];
const EV_MAX_LANES = 3;

// 浅颜色（黄、亮绿……）上用深色字，别的用白字
function evInk(hex) {
  const n = parseInt((hex || '').slice(1), 16);
  if (Number.isNaN(n)) return '#fff';
  const [r, g, b] = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((v) => {
    v /= 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.45 ? '#1d1d1f' : '#fff';
}

function evDay(s) { const [y, m, d] = s.split('-').map(Number); return new Date(y, m - 1, d); }
function evRangeText(e) {
  const a = evDay(e.start), b = evDay(e.end);
  const md = (d) => `${d.getMonth() + 1}月${d.getDate()}日`;
  if (e.start === e.end) return md(a);
  const days = Math.round((b - a) / 864e5) + 1;
  return `${md(a)} – ${md(b)} · ${days} 天`;
}

// 正在新建 / 修改的，先按表单里的样子画在日历上（预览）
function evWithDraft(evs) {
  const f = state.evForm;
  if (!f) return evs;
  const [a, b] = f.start <= f.end ? [f.start, f.end] : [f.end, f.start];
  return [...evs.filter((e) => e.id !== f.id), { id: 'draft', title: f.title.trim() || '新事件', start: a, end: b, color: f.color, yearly: f.yearly }];
}

// 把事件排进一条条「跑道」，跨好几天的在每一格里都在同一高度，连成一条
function evLayout(evs, start, n) {
  const idx = (s) => Math.round((evDay(s) - start) / 864e5);
  const placed = evs.map((e) => ({ e, a: Math.max(0, idx(e.start)), b: Math.min(n - 1, idx(e.end)) }))
    .filter((p) => p.b >= 0 && p.a < n && p.a <= p.b)
    .sort((x, y) => x.a - y.a || (y.b - y.a) - (x.b - x.a));
  const lanes = [];
  const days = Array.from({ length: n }, () => []);
  for (const p of placed) {
    let l = lanes.findIndex((end) => end < p.a);
    if (l < 0) { l = lanes.length; lanes.push(0); }
    lanes[l] = p.b;
    for (let i = p.a; i <= p.b; i++) days[i][l] = p;
  }
  return days;
}

// 一格里的事件条：事件开始那天、每周一写名字；两头是圆角，中间连着
function evCellHtml(day, i) {
  if (!day.length) return { html: '', hidden: 0, tint: '' };
  let html = '';
  let hidden = 0;
  for (let l = 0; l < day.length; l++) {
    const p = day[l];
    if (l >= EV_MAX_LANES) { if (p) hidden++; continue; }
    if (!p) { html += '<div class="ev-gap"></div>'; continue; }
    const s = i === p.a || i % 7 === 0;
    const en = i === p.b || i % 7 === 6;
    const e = p.e;
    const draft = e.id === 'draft';
    html += `<div class="ev ${s ? 's' : ''} ${en ? 'e' : ''} ${draft ? 'draft' : ''}" ${draft ? '' : `data-act="ev-open" data-eid="${e.id}"`}
      style="--ec:${e.color};--et:${evInk(e.color)}" title="${esc(e.title)} · ${esc(evRangeText(e))}${e.yearly ? ' · 每年' : ''}">${s ? esc(e.title) : '&nbsp;'}</div>`;
  }
  const first = day.find(Boolean);
  return { html, hidden, tint: first ? first.e.color : '' };
}

// 选中那天下面：这天有哪些事件 + 新建 / 修改的表单
function evDaySection(evs, key) {
  let h = '';
  const f = state.evForm;
  const list = evs.filter((e) => e.start <= key && e.end >= key && (!f || e.id !== f.id));
  if (list.length) {
    h += '<div class="ev-list">' + list.map((e) => `<button class="ev-row" data-act="ev-open" data-eid="${e.id}" title="点一下修改">
      <i style="background:${e.color}"></i><b>${esc(e.title)}</b><span>${esc(evRangeText(e))}${e.yearly ? ' · 每年' : ''}</span>${icon('edit')}</button>`).join('') + '</div>';
  }
  if (f) h += evFormHtml(f);
  else h += `<button class="ev-add" data-act="ev-new">${icon('plus')}在这天加个事件或节日（旅游、生日、纪念日…）</button>`;
  return h;
}

function evFormHtml(f) {
  const custom = !EV_COLORS.some(([c]) => c === f.color);
  return `<div class="ev-form" style="--ec:${f.color};--et:${evInk(f.color)}">
    <div class="ev-form-t">${f.id ? '修改事件' : '加一个事件或节日'}</div>
    <input id="ev-title" class="ev-title" maxlength="40" placeholder="写点什么，比如：去三亚旅游、妈妈生日" value="${esc(f.title)}" />
    <div class="ev-line"><label>从</label><input id="ev-start" type="date" value="${f.start}" /><label>到</label><input id="ev-end" type="date" value="${f.end}" />
      <span class="ev-hint">也可以直接在上面日历里点结束那天</span></div>
    <div class="ev-line ev-colors"><label>颜色</label>${EV_COLORS.map(([c, n]) => `<button class="ev-sw ${f.color === c ? 'on' : ''}" data-act="ev-color" data-c="${c}" title="${n}" style="background:${c}"></button>`).join('')}
      <label class="ev-sw ev-pick ${custom ? 'on' : ''}" title="自选颜色" style="${custom ? `background:${f.color}` : ''}"><input id="ev-color" type="color" value="${f.color.toLowerCase()}" /></label></div>
    <label class="ev-yearly"><input id="ev-yearly" type="checkbox" ${f.yearly ? 'checked' : ''} />每年都有（生日、纪念日）</label>
    <div class="ev-btns">${f.id ? `<button class="btn sm danger-t" data-act="ev-del">${icon('trash')}删除</button>` : ''}<div class="spacer"></div>
      <button class="btn sm" data-act="ev-cancel">取消</button><button class="btn sm primary" data-act="ev-save">${f.id ? '保存' : '加到日历'}</button></div>
  </div>`;
}

function evOpenNew(day) {
  const used = new Set((state.calData ? state.calData.evs : []).map((e) => e.color));
  const color = (EV_COLORS.find(([c]) => !used.has(c)) || EV_COLORS[0])[0];
  state.evForm = { id: null, title: '', start: day, end: day, color, yearly: false };
}

async function evAct(act, btn) {
  const f = state.evForm;
  if (act === 'ev-new') {
    evOpenNew(state.calSel || ymd(new Date()));
    paintCalendar();
    return evFocus();
  }
  if (act === 'ev-open') {
    // 表单开着时点日历上的条，当作点那一天（选结束日期）
    const cell = btn.closest('.cal-day');
    if (f && cell) return evPickDay(cell.dataset.date);
    const e = state.calData && state.calData.evs.find((x) => String(x.id) === btn.dataset.eid);
    if (!e) return;
    state.evForm = { id: e.id, title: e.title, start: e.start, end: e.end, color: e.color, yearly: e.yearly };
    if (cell) state.calSel = cell.dataset.date;
    paintCalendar();
    return evFocus();
  }
  if (!f) return;
  if (act === 'ev-color') { f.color = btn.dataset.c; return evRepaint(true); }
  if (act === 'ev-cancel') { state.evForm = null; return paintCalendar(); }
  if (act === 'ev-save') return evSave();
  if (act === 'ev-del') {
    const old = state.calData.evs.find((x) => x.id === f.id);
    try { await invoke('event_delete', { id: f.id }); } catch (err) { return toast(String(err), true); }
    state.evForm = null;
    await renderCalendar();
    toast(`已删除「${old ? old.title : f.title}」`, false, old ? { action: { label: '撤销', fn: async () => {
      await invoke('event_save', { id: null, title: old.title, start: old.start, end: old.end, color: old.color, yearly: old.yearly });
      await renderCalendar();
      toast('已恢复');
    } } } : {});
  }
}

async function evSave() {
  const f = state.evForm;
  if (!f) return;
  if (!f.title.trim()) { toast('写一下是什么事', true); return evFocus(); }
  try {
    await invoke('event_save', { id: f.id, title: f.title, start: f.start, end: f.end, color: f.color, yearly: f.yearly });
  } catch (err) { return toast(String(err), true); }
  const isNew = !f.id;
  state.evForm = null;
  await renderCalendar();
  toast(isNew ? `已加到日历：${f.title.trim()}` : '已保存');
}

// 表单开着时在日历上点一天：早于开始就改开始，不然改结束
function evPickDay(day) {
  const f = state.evForm;
  if (day < f.start) f.start = day;
  else f.end = day;
  evRepaint(true);
}

function evFocus() {
  const t = $('ev-title');
  if (t) { t.focus(); t.setSelectionRange(t.value.length, t.value.length); }
}

// 只重画日历格（表单不动，正在打的字和焦点都还在）；form 为真时表单上的日期、颜色也跟着更新
function evRepaint(form) {
  const f = state.evForm;
  const cal = listEl.querySelector('.cal');
  if (cal && state.calData) cal.outerHTML = calGridHtml();
  const box = listEl.querySelector('.ev-form');
  if (form && box && f) {
    box.style.setProperty('--ec', f.color);
    box.style.setProperty('--et', evInk(f.color));
    $('ev-start').value = f.start;
    $('ev-end').value = f.end;
    const custom = !EV_COLORS.some(([c]) => c === f.color);
    for (const b of box.querySelectorAll('.ev-sw')) b.classList.toggle('on', b.classList.contains('ev-pick') ? custom : b.dataset.c === f.color);
    const pick = box.querySelector('.ev-pick');
    pick.style.background = custom ? f.color : '';
    if (!custom) $('ev-color').value = f.color.toLowerCase();
  }
}

listEl.addEventListener('input', (e) => {
  const f = state.evForm;
  if (!f || !e.target.closest('.ev-form')) return;
  const id = e.target.id;
  if (id === 'ev-title') f.title = e.target.value;
  else if (id === 'ev-start' && e.target.value) f.start = e.target.value;
  else if (id === 'ev-end' && e.target.value) f.end = e.target.value;
  else if (id === 'ev-color') f.color = e.target.value.toUpperCase();
  else if (id === 'ev-yearly') f.yearly = e.target.checked;
  evRepaint(id === 'ev-color');
});
listEl.addEventListener('change', (e) => {
  if (state.evForm && e.target.id === 'ev-yearly') state.evForm.yearly = e.target.checked;
});
listEl.addEventListener('keydown', (e) => {
  if (!state.evForm || !e.target.closest || !e.target.closest('.ev-form')) return;
  if (e.key === 'Enter' && e.target.id === 'ev-title' && !e.isComposing) { e.preventDefault(); evSave(); }
  else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); state.evForm = null; paintCalendar(); }
});

// 未来 7 天：那天有事件的，在标题后面标个彩色小签
async function loadNext7Events() {
  const n = new Date();
  const a = ymd(n);
  const b = ymd(new Date(n.getFullYear(), n.getMonth(), n.getDate() + 6));
  try { state.next7Ev = await invoke('event_list', { start: a, end: b }); } catch (e) { state.next7Ev = []; }
}
function evPills(key) {
  return (state.next7Ev || []).filter((e) => e.start <= key && e.end >= key)
    .map((e) => `<span class="ev-pill" style="--ec:${e.color};--et:${evInk(e.color)}" title="${esc(evRangeText(e))}">${esc(e.title)}</span>`).join('');
}
// 把事件小签插到分组标题的文字后面
function evSec(html, key) {
  const pills = evPills(key);
  return pills ? html.replace('</span><span class="n">', `</span>${pills}<span class="n">`) : html;
}
