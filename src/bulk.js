// ---------- 0.21.0：点空白处收起、优先级整行底色、多选批量操作 ----------
// 用到 main.js 里的 state、invoke、listEl、headEl、toast、renderList、refresh 等

// ---------- 优先级整行底色 ----------
// 设置里这一级选了颜色才加（空的是不加底色）；做完的不加
function prioTint(it) {
  const s = state.settings;
  if (it.done || !it.prio || !s || s.prio_on === false) return '';
  const pc = s.prio_colors || {};
  return pc[it.prio] ? 'pr-' + it.prio : '';
}

// ---------- 删除后可以撤销 ----------
function undoableDelete(token, text) {
  toast(text, false, token ? {
    icon: 'trash',
    action: { label: '撤销', fn: async () => { const n = await invoke('undo_delete', { token }); toast(n > 1 ? `已恢复 ${n} 条` : '已恢复'); } },
  } : {});
}

// ---------- 点空白处 / Esc：收起展开的东西 ----------
// 返回 true 表示确实收起了什么（Esc 用它判断要不要拦下）
function collapseOpen() {
  let changed = false;
  if (state.detailId != null) {
    saveNote().catch(() => {});
    state.detailId = null;
    state.detailData = null;
    changed = true;
  }
  if (state.editing != null) { state.editing = null; changed = true; }
  if (state.followId != null) { state.followId = null; changed = true; }
  if (state.confirmDel != null) { state.confirmDel = null; changed = true; }
  if (state.view === 'plan' && state.planRemind != null) { state.planRemind = null; changed = true; }
  if (state.multi.size || state.selectMode) { clearMulti(false); changed = true; }
  if (state.bulkArmed || state.clearArmed) { state.bulkArmed = null; state.clearArmed = false; changed = true; }
  const ask = $('ask-box');
  if (ask && ask.innerHTML.trim() && !ask.querySelector('.loading, [disabled]')) { askBox.close(); changed = true; }
  if (changed) { renderHead(); renderList(); }
  return changed;
}

// 点到的是「空白」：不是按钮、输入框、链接，不在展开的面板、菜单、提示、多选条里
const NOT_BLANK = 'button, a, input, textarea, select, label, summary, [data-act], [contenteditable], .detail, .edit, .follow, .plan-remind, '
  + '.ctx-menu, .toast, .bulk, #composer, .settings, #side, .toolbar, .cal, .chip, .pl, .psec, .adv, .brief, .focus-card';
document.addEventListener('click', (e) => {
  if (e.button !== 0 || e.defaultPrevented) return;
  const t = e.target;
  if (!t || !t.isConnected || !t.closest) return;
  if (t.closest(NOT_BLANK)) return;
  // 刚拖着选了文字：不算点空白
  if (String(window.getSelection() || '').trim()) return;
  collapseOpen();
});

// ---------- 多选 ----------
const MULTI_VIEWS = ['today', 'next7', 'upcoming', 'later', 'all', 'done'];
function canMulti() {
  return !state.query && MULTI_VIEWS.includes(state.view);
}

function headTools() {
  const on = state.selectMode;
  let h = '<div class="spacer"></div><div class="head-tools">';
  if (state.view === 'done') {
    h += state.clearArmed
      ? `<button class="btn sm danger-soft" data-bulk="clear">${icon('trash')}再点一下，清空全部已完成</button>`
      : `<button class="btn sm ghost" data-bulk="clear" title="把已完成的全部删掉，可以撤销">${icon('trash')}清空</button>`;
  }
  h += `<button class="btn sm ${on ? 'on' : 'ghost'}" data-bulk="mode" title="多选：也可以按住 ${IS_MAC ? '⌘' : 'Ctrl'} 或 Shift 点几条">${icon('checkSquare')}${on ? '完成选择' : '选择'}</button>`;
  return h + '</div>';
}

function clearMulti(render = true) {
  state.multi.clear();
  state.multiAnchor = null;
  state.selectMode = false;
  state.bulkArmed = null;
  if (render) { renderHead(); syncMulti(); }
}

function rowIds() {
  return [...listEl.querySelectorAll('.item[data-id]')].filter((x) => !x.classList.contains('completing')).map((x) => Number(x.dataset.id));
}

function selectAll() {
  const ids = rowIds();
  if (!ids.length) return;
  const all = ids.every((id) => state.multi.has(id));
  if (all) return clearMulti();
  ids.forEach((id) => state.multi.add(id));
  state.selectMode = true;
  renderHead();
  syncMulti();
}

// 列表重画以后：选中的标出来，不在列表里的去掉；底部的多选条跟着变
function syncMulti() {
  const ids = new Set(rowIds());
  if (canMulti()) {
    for (const id of [...state.multi]) if (!ids.has(id)) state.multi.delete(id);
  } else if (state.multi.size || state.selectMode) {
    state.multi.clear();
    state.selectMode = false;
  }
  listEl.classList.toggle('selmode', state.selectMode && canMulti());
  listEl.querySelectorAll('.item[data-id]').forEach((el) => el.classList.toggle('multi', state.multi.has(Number(el.dataset.id))));
  renderBulk();
}

function selectedItems() {
  return [...state.multi].map((id) => ITEM_CACHE.get(id)).filter(Boolean);
}

function renderBulk() {
  let bar = $('bulk');
  const n = state.multi.size;
  if (!state.selectMode || !canMulti()) {
    document.body.classList.remove('has-bulk');
    if (bar) bar.remove();
    return;
  }
  if (!bar) {
    bar = document.createElement('div');
    bar.id = 'bulk';
    bar.className = 'bulk';
    document.querySelector('.content').appendChild(bar);
  }
  document.body.classList.add('has-bulk');
  const items = selectedItems();
  const done = state.view === 'done' || (items.length && items.every((i) => i.done));
  const dis = n ? '' : 'disabled';
  const b = (act, ic, label, cls = '') => `<button class="bk ${cls}" data-bulk="${act}" ${dis}>${icon(ic)}<span>${label}</span></button>`;
  let h = `<span class="bn">${n ? `已选 <b>${n}</b> 条` : '点几条来选'}</span>`;
  h += `<button class="bk" data-bulk="all">${icon('checkSquare')}<span>全选</span></button><i class="bsep"></i>`;
  if (done) h += b('reopen', 'undo', '恢复');
  else {
    h += b('done', 'checkCircle', '完成') + b('tomorrow', 'arrowRight', '推到明天') + b('later', 'inbox', '待安排') + b('cat', 'layers', '分类');
  }
  h += state.bulkArmed === 'del' && n
    ? `<button class="bk danger armed" data-bulk="del">${icon('trash')}<span>确认删除 ${n} 条</span></button>`
    : b('del', 'trash', '删除', 'danger');
  h += `<i class="bsep"></i><button class="icon-btn sm" data-bulk="cancel" title="取消多选（Esc）">${icon('x')}</button>`;
  bar.innerHTML = h;
}

// 选中 / 取消一条；Shift 连着选一段
function toggleRow(id, range) {
  const ids = rowIds();
  if (range && state.multiAnchor != null && ids.includes(state.multiAnchor)) {
    const [a, z] = [ids.indexOf(state.multiAnchor), ids.indexOf(id)].sort((x, y) => x - y);
    ids.slice(a, z + 1).forEach((x) => state.multi.add(x));
  } else {
    if (state.multi.has(id)) state.multi.delete(id);
    else state.multi.add(id);
    state.multiAnchor = id;
  }
  state.bulkArmed = null;
  const was = state.selectMode;
  state.selectMode = true;
  if (!was) renderHead();
  syncMulti();
}

// 多选时点一行就是选它（勾也变成选择框）；平时按住 Ctrl / ⌘ / Shift 点也能开始多选
listEl.addEventListener('click', (e) => {
  if (!canMulti()) return;
  const row = e.target.closest('.item[data-id]');
  if (!row || !row.closest('#list') || row.classList.contains('completing')) return;
  if (e.target.closest('.detail, .edit, .title-input')) return;
  const mod = e.ctrlKey || e.metaKey;
  if (!state.selectMode && !mod && !e.shiftKey) return;
  e.preventDefault();
  e.stopPropagation();
  toggleRow(Number(row.dataset.id), e.shiftKey);
}, true);
// Shift 点的时候别顺便选中一片文字
listEl.addEventListener('mousedown', (e) => {
  if (e.shiftKey && canMulti() && e.target.closest('.item[data-id]') && !e.target.closest('input, textarea')) e.preventDefault();
});

document.addEventListener('click', async (e) => {
  const btn = e.target.closest('[data-bulk]');
  if (!btn || btn.disabled) return;
  e.stopPropagation();
  try { await bulkAction(btn.dataset.bulk, btn); } catch (err) { toast(String(err), true); }
});

let armTimer;
function arm(key) {
  clearTimeout(armTimer);
  armTimer = setTimeout(() => {
    if (key === 'clear') { state.clearArmed = false; renderHead(); } else { state.bulkArmed = null; renderBulk(); }
  }, 4000);
}

async function bulkAction(act, btn) {
  const ids = [...state.multi];
  const n = ids.length;
  if (act === 'mode') {
    if (state.selectMode) clearMulti();
    else { state.selectMode = true; state.detailId = null; state.editing = null; renderHead(); syncMulti(); }
    return;
  }
  if (act === 'all') return selectAll();
  if (act === 'cancel') return clearMulti();
  if (act === 'clear') {
    if (!state.clearArmed) { state.clearArmed = true; renderHead(); return arm('clear'); }
    state.clearArmed = false;
    const [token, cnt] = await invoke('clear_done');
    clearMulti();
    return undoableDelete(token, cnt ? `已清空 ${cnt} 条已完成` : '没有已完成的');
  }
  if (!n) return;
  if (act === 'del') {
    if (state.bulkArmed !== 'del') { state.bulkArmed = 'del'; renderBulk(); return arm('del'); }
    state.bulkArmed = null;
    const token = await invoke('delete_items', { ids });
    clearMulti();
    return undoableDelete(token, `已删除 ${n} 条`);
  }
  if (act === 'done') {
    const c = await invoke('bulk_complete', { ids });
    clearMulti();
    return toast(`完成了 ${c} 条`, false, { action: { label: '撤销', fn: async () => { await invoke('bulk_reopen', { ids }); toast('已撤销'); } } });
  }
  if (act === 'reopen') {
    const c = await invoke('bulk_reopen', { ids });
    clearMulti();
    return toast(`已恢复 ${c} 条`);
  }
  if (act === 'tomorrow' || act === 'later') {
    const c = await invoke('bulk_move', { ids, to: act });
    clearMulti();
    return toast(act === 'later' ? `${c} 条放进了「待安排」` : `${c} 条推到了明天`);
  }
  if (act === 'cat') {
    const r = btn.getBoundingClientRect();
    const cats = state.settings.categories;
    const move = (c, label) => async () => {
      const k = await invoke('bulk_move', { ids, to: 'cat:' + c });
      clearMulti();
      toast(`${k} 条放进了${label}`);
    };
    const entries = [...cats.map((c, i) => ({ label: c, dot: catColor(i), fn: move(c, `「${c}」`) })), { sep: true }, { label: '未分类', icon: 'layers', fn: move('', '「未分类」') }];
    openCtx(entries, r.left, r.top);
    // 菜单往上弹，不挡住多选条
    const m = document.querySelector('.ctx-menu');
    if (m) m.style.top = Math.max(6, r.top - m.offsetHeight - 6) + 'px';
  }
}
