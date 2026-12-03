// ---------- 已跟进、跟进记录（0.23.0；0.26.0 起「等回复」并进「已跟进」） ----------
// 一件事不只有「做完 / 没做完」：
// 已跟进：这次跟进做完了，事情还没完 → 记一句，选下次什么时候再看，待办留着、日期后移，到那天自动回到今天
// 选时间时可以顺手标「等客户」「等内部」：只在待办上显示一个小标记，不另开列表
// 每次都在详情里追加一条带时间的记录，不覆盖备注。
state.followId = null;   // 打开着「已跟进」面板的那条
state.followMark = '';   // 面板里选的标记：'' 不标 / 客户 / 内部
state.logEdit = null;

const MARKS = [['', '不用等'], ['客户', '等客户'], ['内部', '等内部']];
// 老版本的「等采购」「等财务」升级时都改成了「内部」；这里再兜一下
function markOf(it) {
  const w = (it && it.wait_on) || '';
  return !w ? '' : w === '客户' ? '客户' : '内部';
}

function daysBetween(a, b) {
  const d0 = new Date(a.getFullYear(), a.getMonth(), a.getDate());
  const d1 = new Date(b.getFullYear(), b.getMonth(), b.getDate());
  return Math.round((d1 - d0) / 86400000);
}
// 标着在等的，到了那天（今天或以前）：已经回到「今天」，去问问
function waitDue(it) {
  return !!(it.wait_on && it.due_at && parseDt(it.due_at) < startOfTomorrow());
}

// 列表上：小标记「等客户 · 3 天」；跟进过几次
function followChips(it) {
  if (it.done) return it.follow_count ? `<button class="chip-btn" data-act="d-open" title="跟进记录">${icon('reply')}跟进 ${it.follow_count}</button>` : '';
  let h = '';
  const m = markOf(it);
  if (m) {
    const due = waitDue(it);
    const n = it.wait_since ? daysBetween(parseDt(it.wait_since), new Date()) : 0;
    const tip = `${due ? '到了说好的日子，去问一下。' : ''}${n > 0 ? `已经等了 ${n} 天。` : ''}点这里记录跟进结果`;
    h += `<button class="wait-chip ${due ? 'due' : ''}" data-act="fu-follow" title="${tip}">等${esc(m)}${n > 0 ? `<span class="wd">· ${n} 天</span>` : ''}</button>`;
  }
  if (it.follow_count) h += `<button class="chip-btn" data-act="d-open" title="跟进记录：${it.follow_count} 条">${icon('reply')}跟进 ${it.follow_count}</button>`;
  return h;
}

// 下次的时间：原来有时刻的沿用（17:00 还是 17:00），没有就早上 9 点
function keepTime(it) {
  return it.kind !== 'none' && it.due_at ? it.due_at.slice(11, 16) : '09:00';
}
function nextChoices(it) {
  const n = new Date();
  const day = (k) => ymd(new Date(n.getFullYear(), n.getMonth(), n.getDate() + k));
  const monday = (8 - n.getDay()) % 7 || 7;
  const t = keepTime(it);
  return [['明天', day(1)], ['后天', day(2)], ['3 天后', day(3)], ['下周一', day(monday)], ['一周后', day(7)]].map(([l, d]) => [l, `${d} ${t}:00`]);
}

function followPanel(it) {
  const mark = state.followMark;
  const choices = nextChoices(it);
  let h = `<div class="follow">
    <div class="fu-head">${icon('reply')}<b>已跟进</b><span class="fu-tip">这次跟进做完了，选下次什么时候再看；到了那天自动回到今天</span></div>
    <div class="fu-row"><label>在等</label><div class="fu-chips">${MARKS.map(([v, l]) => `<button class="fu-who ${v === mark ? 'on' : ''}" data-act="fu-mark" data-m="${v}" title="${v ? `只在待办上标一个「${l}」，不影响时间` : '不标'}">${l}</button>`).join('')}</div></div>
    <div class="fu-row"><label>下次跟进</label><div class="fu-chips">${choices.map(([l, v]) => `<button class="mini fu-go" data-act="fu-go" data-v="${v}" title="${esc(fmtWhen({ kind: 'remind', due_at: v }))}">${l}</button>`).join('')}
      <input class="fu-date" type="date" min="${ymd(new Date())}" title="选别的日子" /></div></div>
    <div class="fu-row"><label>记一句</label><input class="fu-input" maxlength="300" placeholder="可不填，比如：已发 PI，等付款；采购说三天后到仓" /></div>`;
  if (markOf(it)) h += `<div class="fu-foot"><button class="link" data-act="fu-stop">${icon('check')}${esc(markOf(it) === '客户' ? '客户' : '内部')}已经回了，去掉标记（时间不变）</button></div>`;
  return h + '</div>';
}

async function openFollow(id) {
  const it = ITEM_CACHE.get(id);
  if (state.followId === id) { state.followId = null; return renderList(); }
  state.followId = id;
  state.followMark = markOf(it);
  state.editing = null;
  state.titleEdit = null;
  await renderList();
  const el = listEl.querySelector(`.item[data-id="${id}"] .follow`);
  if (el) el.scrollIntoView({ block: 'nearest', behavior: reduceMotion() ? 'auto' : 'smooth' });
}

// 选好了下次的时间：保存。这条待办离开当前列表的，先收起来
async function commitFollow(itemEl, id, next) {
  const it = ITEM_CACHE.get(id) || {};
  const text = (itemEl.querySelector('.fu-input') || {}).value || '';
  const mark = state.followMark;
  const leaves = state.view === 'today' && !state.category && !it.pinned;
  state.followId = null;
  if (leaves && itemEl) await collapseRow(itemEl);
  const saved = await invoke('follow_up', { id, next, text, mark });
  const when = fmtWhen({ kind: 'remind', due_at: next });
  toast(`已跟进${mark ? '，等' + mark : ''}，下次 ${when}`, false, { icon: 'reply' });
  if (!leaves) state.flashId = saved.id;
  await refresh();
  setTimeout(() => { state.flashId = null; }, 2000);
}

async function followAction(act, btn, id) {
  const itemEl = btn.closest('.item');
  if (act === 'fu-follow') return openFollow(id);
  if (act === 'fu-mark') {
    state.followMark = btn.dataset.m;
    itemEl.querySelectorAll('.fu-who').forEach((b) => b.classList.toggle('on', b === btn));
    return;
  }
  if (act === 'fu-go') return commitFollow(itemEl, id, btn.dataset.v);
  if (act === 'fu-stop') {
    state.followId = null;
    await invoke('stop_wait', { id });
    toast('对方回了，去掉了标记');
    return refresh();
  }
  if (act === 'fu-log-del') {
    await invoke('log_delete', { id: Number(btn.closest('.log').dataset.lid) });
    return;
  }
  if (act === 'fu-log-edit') { state.logEdit = Number(btn.closest('.log').dataset.lid); return renderList(); }
}

// 自选日子
listEl.addEventListener('change', (e) => {
  if (!e.target.classList.contains('fu-date') || !e.target.value) return;
  const itemEl = e.target.closest('.item');
  const id = Number(itemEl.dataset.id);
  const it = ITEM_CACHE.get(id) || {};
  commitFollow(itemEl, id, `${e.target.value} ${keepTime(it)}:00`).catch((err) => toast(String(err), true));
});

// ---------- 详情里的跟进记录（时间线） ----------
function logWhen(s) {
  const d = parseDt(s);
  const now = new Date();
  const md = d.getFullYear() === now.getFullYear() ? `${d.getMonth() + 1}月${d.getDate()}日` : `${d.getFullYear()}年${d.getMonth() + 1}月${d.getDate()}日`;
  return `${md} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
const LOG_ICON = { follow: 'reply', wait: 'hourglass', back: 'check', note: 'note' };

function logSection(d) {
  const it = d.item;
  const logs = d.logs || [];
  let h = `<div class="d-sec">${icon('reply')}<span>跟进记录</span>${logs.length ? `<span class="n">${logs.length}</span>` : ''}<div class="spacer"></div>`;
  if (!it.done) h += `<button class="mini" data-act="fu-follow">${icon('reply')}已跟进</button>`;
  h += '</div><div class="logs">';
  h += `<div class="log first"><i class="lg-dot"></i><span class="lg-at">${esc(logWhen(it.created_at))}</span><span class="lg-tx muted">记下这条待办</span></div>`;
  for (const l of logs) {
    const tx = state.logEdit === l.id
      ? `<input class="log-edit" value="${esc(l.text)}" maxlength="300" />`
      : `<span class="lg-tx" data-act="fu-log-edit" title="点击修改">${esc(l.text)}</span>`;
    h += `<div class="log k-${esc(l.kind)}" data-lid="${l.id}"><i class="lg-dot">${icon(LOG_ICON[l.kind] || 'note')}</i><span class="lg-at">${esc(logWhen(l.at))}</span>${tx}
      <button class="icon-btn xs danger" data-act="fu-log-del" title="删除这条记录">${icon('x')}</button></div>`;
  }
  if (!it.done && it.kind !== 'none' && it.due_at) {
    const when = fmtWhen(it);
    const label = markOf(it) ? `下次跟进 · ${esc(when)} · 等${esc(markOf(it))}` : `下次跟进 · ${esc(when)}`;
    h += `<div class="log next ${isOverdue(it) ? 'late' : ''}"><i class="lg-dot">${icon('clock')}</i><span class="lg-tx">${label}</span></div>`;
  } else if (it.done && it.done_at) {
    h += `<div class="log next done"><i class="lg-dot">${icon('check')}</i><span class="lg-at">${esc(logWhen(it.done_at))}</span><span class="lg-tx">完成</span></div>`;
  }
  h += `<div class="log add">${icon('plus')}<input class="log-input" maxlength="300" placeholder="加一条跟进记录，回车保存（不改时间）" /></div>`;
  return h + '</div>';
}

async function commitLogEdit(input, cancel) {
  if (input.dataset.done) return;
  input.dataset.done = '1';
  const lid = state.logEdit;
  state.logEdit = null;
  const v = input.value.trim();
  if (!cancel && v !== input.defaultValue.trim()) {
    try { await invoke('log_edit', { id: lid, text: v }); } catch (err) { toast(String(err), true); }
  }
  await renderList();
}

listEl.addEventListener('keydown', async (e) => {
  const t = e.target;
  if (e.isComposing || e.keyCode === 229) return;
  if (t.classList.contains('log-input')) {
    if (e.key === 'Enter' && t.value.trim()) {
      e.preventDefault();
      const itemId = Number(t.closest('.detail').dataset.id);
      const text = t.value;
      t.value = '';
      state.focusLog = true;
      try { await invoke('log_add', { itemId, text }); } catch (err) { toast(String(err), true); }
    } else if (e.key === 'Escape' && t.value) { e.stopPropagation(); t.value = ''; }
  } else if (t.classList.contains('log-edit')) {
    if (e.key === 'Enter') commitLogEdit(t, false);
    else if (e.key === 'Escape') { e.stopPropagation(); commitLogEdit(t, true); }
  } else if (t.classList.contains('fu-input')) {
    // 回车：用第一个选项（明天）；Esc 收起
    if (e.key === 'Enter') { e.preventDefault(); const b = t.closest('.follow').querySelector('.fu-go'); if (b) b.click(); }
    else if (e.key === 'Escape') { e.stopPropagation(); state.followId = null; renderList(); }
  }
});
listEl.addEventListener('focusout', (e) => {
  if (e.target.classList.contains('log-edit')) commitLogEdit(e.target, false);
});

function afterFollowRender() {
  const le = listEl.querySelector('.log-edit');
  if (le) { le.focus(); le.setSelectionRange(le.value.length, le.value.length); return; }
  if (state.focusLog) {
    state.focusLog = false;
    const li = listEl.querySelector('.log-input');
    if (li) li.focus();
  }
}
