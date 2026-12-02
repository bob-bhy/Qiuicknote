// ---------- 0.23.0：已跟进、等回复、跟进记录 ----------
// 一件事不只有「做完 / 没做完」：
// - 已跟进：这次跟进做完了，事情还没完 → 记一句，选下次什么时候再看，待办留着、日期后移
// - 等回复：自己这边做完了，在等客户或其他部门 → 进「等回复」列表，不占今天，到了那天自动回到今天
// 每次都在详情里追加一条带时间的记录，不覆盖备注。
state.followId = null;   // 打开着「已跟进 / 等回复」面板的那条
state.followMode = 'follow'; // follow / wait
state.followWho = '';
state.logEdit = null;

const WAIT_BASE = ['客户', '其他部门'];
function waitWhoList() {
  const tags = (state.settings && state.settings.wait_tags) || [];
  return [...WAIT_BASE, ...tags.filter((t) => t && !WAIT_BASE.includes(t))];
}

function daysBetween(a, b) {
  const d0 = new Date(a.getFullYear(), a.getMonth(), a.getDate());
  const d1 = new Date(b.getFullYear(), b.getMonth(), b.getDate());
  return Math.round((d1 - d0) / 86400000);
}
// 等回复的到了那天（今天或以前）：已经回到「今天」
function waitDue(it) {
  return !!(it.wait_on && it.due_at && parseDt(it.due_at) < startOfTomorrow());
}
function waitedText(it) {
  if (!it.wait_since) return '';
  const n = daysBetween(parseDt(it.wait_since), new Date());
  return n <= 0 ? '今天开始等' : `已等 ${n} 天`;
}

// 列表上：在等谁、等了几天；跟进过几次
function followChips(it) {
  if (it.done) return it.follow_count ? `<button class="chip-btn" data-act="d-open" title="跟进记录">${icon('reply')}跟进 ${it.follow_count}</button>` : '';
  let h = '';
  if (it.wait_on) {
    const due = waitDue(it);
    const tip = due ? '到了说好的日子，去问一下；点这里记录跟进结果' : '点这里：对方回了、改等谁、改哪天再看';
    h += `<button class="wait-chip ${due ? 'due' : ''}" data-act="fu-wait" title="${tip}">${icon('hourglass')}等${esc(it.wait_on)}回复<span class="wd">· ${due ? '到日子了，去问问' : esc(waitedText(it))}</span></button>`;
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
  const mode = state.followMode;
  const who = state.followWho || it.wait_on || '客户';
  const choices = nextChoices(it);
  let h = `<div class="follow" data-mode="${mode}">
    <div class="fu-tabs">
      <button class="fu-tab ${mode === 'follow' ? 'on' : ''}" data-act="fu-mode" data-m="follow">${icon('reply')}已跟进</button>
      <button class="fu-tab ${mode === 'wait' ? 'on' : ''}" data-act="fu-mode" data-m="wait">${icon('hourglass')}等回复</button>
      <span class="fu-tip">${mode === 'follow' ? '这次跟进做完了，事情还没完：选下次什么时候再看' : '自己这边做完了，在等别人：不占今天，到了那天自动回到今天'}</span>
    </div>`;
  if (mode === 'wait') {
    h += `<div class="fu-row"><label>等谁</label><div class="fu-chips">${waitWhoList().map((w, i) => `<button class="fu-who ${w === who ? 'on' : ''} ${i === 1 ? 'gap' : ''}" data-act="fu-who" data-w="${esc(w)}">${esc(w)}</button>`).join('')}</div></div>`;
  }
  h += `<div class="fu-row"><label>${mode === 'wait' ? '哪天再看' : '下次跟进'}</label><div class="fu-chips">${choices.map(([l, v]) => `<button class="mini fu-go" data-act="fu-go" data-v="${v}" title="${esc(fmtWhen({ kind: 'remind', due_at: v }))}">${l}</button>`).join('')}
      <input class="fu-date" type="date" min="${ymd(new Date())}" title="选别的日子" /></div></div>
    <div class="fu-row"><label>记一句</label><input class="fu-input" maxlength="300" placeholder="${mode === 'wait' ? '可不填，比如：已发 PI，等付款' : '可不填，比如：采购说三天后到仓'}" /></div>`;
  if (it.wait_on) h += `<div class="fu-foot"><button class="link" data-act="fu-stop">${icon('check')}${esc(it.wait_on)}已经回了，不用再等</button></div>`;
  return h + '</div>';
}

async function openFollow(id, mode) {
  const it = ITEM_CACHE.get(id);
  if (state.followId === id && state.followMode === mode) { state.followId = null; return renderList(); }
  state.followId = id;
  state.followMode = mode;
  state.followWho = (it && it.wait_on) || '';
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
  const mode = state.followMode;
  const who = state.followWho || it.wait_on || '客户';
  const leaves = (state.view === 'today' && !state.category && !it.pinned) || (state.view === 'waiting' && mode === 'follow');
  state.followId = null;
  if (leaves && itemEl) await collapseRow(itemEl);
  const saved = mode === 'wait'
    ? await invoke('wait_reply', { id, who, next, text })
    : await invoke('follow_up', { id, next, text });
  const when = fmtWhen({ kind: 'remind', due_at: next });
  toast(mode === 'wait' ? `等${who}回复，${when}再看` : `已跟进，下次 ${when}`, false, { icon: mode === 'wait' ? 'hourglass' : 'reply' });
  if (!leaves) state.flashId = saved.id;
  await refresh();
  setTimeout(() => { state.flashId = null; }, 2000);
}

async function followAction(act, btn, id) {
  const itemEl = btn.closest('.item');
  if (act === 'fu-follow') return openFollow(id, 'follow');
  if (act === 'fu-wait') return openFollow(id, 'wait');
  if (act === 'fu-mode') {
    state.followMode = btn.dataset.m;
    const keep = (itemEl.querySelector('.fu-input') || {}).value || '';
    await renderList();
    const inp = listEl.querySelector('.fu-input');
    if (inp) inp.value = keep;
    return;
  }
  if (act === 'fu-who') {
    state.followWho = btn.dataset.w;
    itemEl.querySelectorAll('.fu-who').forEach((b) => b.classList.toggle('on', b === btn));
    return;
  }
  if (act === 'fu-go') return commitFollow(itemEl, id, btn.dataset.v);
  if (act === 'fu-stop') {
    state.followId = null;
    await invoke('stop_wait', { id });
    toast('不用再等了，回到普通待办');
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
  if (!it.done) h += `<button class="mini" data-act="fu-follow">${icon('reply')}已跟进</button><button class="mini" data-act="fu-wait">${icon('hourglass')}等回复</button>`;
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
    const label = it.wait_on ? `等${esc(it.wait_on)}回复 · ${esc(when)} 再看` : `下次跟进 · ${esc(when)}`;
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

// 「等回复」页：到了日子的（已经回到今天）放上面，其余按哪天再看排
function waitingGroups(items) {
  const due = items.filter(waitDue);
  const rest = items.filter((i) => !waitDue(i));
  let h = '';
  if (due.length) h += sec('到日子了 · 已回到今天', due.length, 'red') + box(due);
  if (rest.length) h += (due.length ? sec('还在等', rest.length) : '') + box(rest);
  return h;
}
