// ---------- 右键菜单 ----------
// 待办、日历上的待办、周计划的一行，右键弹出自己的菜单（完成、改时间、分类、删除…），
// 不再弹浏览器那个「返回 / 刷新 / 打印 / 检查」的菜单。输入框里右键还是系统的（剪切、复制、粘贴）。

const ctx = { el: null, sub: null };

function closeCtx() {
  if (ctx.el) ctx.el.remove();
  if (ctx.sub) ctx.sub.remove();
  ctx.el = ctx.sub = null;
  document.querySelectorAll('.ctx-target').forEach((x) => x.classList.remove('ctx-target'));
}

// entries: [{ label, icon, kbd, fn, sub: [...], danger, on, sep, dot, keep }]
function ctxMenuEl(entries, cls = '') {
  const m = document.createElement('div');
  m.className = 'ctx-menu ' + cls;
  m.innerHTML = entries.map((e, i) => {
    if (e.sep) return '<div class="ctx-sep"></div>';
    const lead = e.dot ? `<i class="dot" style="--c:${e.dot}"></i>` : e.icon ? icon(e.icon) : '<span class="ic"></span>';
    const tail = e.sub ? icon('chevronRight', 'ctx-arrow') : e.on ? icon('check', 'ctx-on') : e.kbd ? `<span class="ctx-kbd">${esc(e.kbd)}</span>` : '';
    return `<button class="ctx-it ${e.danger ? 'danger' : ''} ${e.sub ? 'has-sub' : ''}" data-i="${i}">${lead}<span class="ctx-l">${esc(e.label)}</span>${tail}</button>`;
  }).join('');
  m.addEventListener('mousedown', (ev) => ev.stopPropagation());
  m.addEventListener('click', async (ev) => {
    const b = ev.target.closest('.ctx-it');
    if (!b) return;
    const e = entries[Number(b.dataset.i)];
    if (e.sub) return openSub(b, e.sub);
    if (e.keep) return e.fn(b);
    closeCtx();
    try { await e.fn(); } catch (err) { toast(String(err), true); }
  });
  m.addEventListener('mouseover', (ev) => {
    const b = ev.target.closest('.ctx-it');
    if (!b || b.parentElement !== m) return;
    const e = entries[Number(b.dataset.i)];
    if (e.sub) openSub(b, e.sub);
    else if (ctx.sub && m === ctx.el) { ctx.sub.remove(); ctx.sub = null; }
  });
  return m;
}

function place(m, x, y, alt) {
  document.body.appendChild(m);
  const w = m.offsetWidth;
  const h = m.offsetHeight;
  if (x + w > window.innerWidth - 6) x = alt != null ? alt - w : window.innerWidth - w - 6;
  if (y + h > window.innerHeight - 6) y = Math.max(6, window.innerHeight - h - 6);
  m.style.left = Math.max(6, x) + 'px';
  m.style.top = y + 'px';
}

function openSub(btn, entries) {
  if (ctx.sub && ctx.sub.dataset.for === btn.dataset.i) return;
  if (ctx.sub) ctx.sub.remove();
  const m = ctxMenuEl(entries, 'ctx-sub');
  m.dataset.for = btn.dataset.i;
  ctx.sub = m;
  const r = btn.getBoundingClientRect();
  place(m, r.right + 2, r.top - 5, r.left - 2);
  ctx.el.querySelectorAll('.ctx-it.open').forEach((x) => x.classList.remove('open'));
  btn.classList.add('open');
}

function openCtx(entries, x, y, target) {
  closeCtx();
  if (target) target.classList.add('ctx-target');
  ctx.el = ctxMenuEl(entries);
  place(ctx.el, x, y);
}

// 点了菜单里的「完成」「置顶」这些：列表上有这一行就点那一行的按钮（动画、撤销都一样），没有就直接调后台
function rowBtn(rowEl, act) {
  return rowEl && rowEl.isConnected ? rowEl.querySelector(`[data-act="${act}"]`) : null;
}

// 右键「已跟进」「等回复」：列表上的直接打开面板；日历格子里的先选中那天
async function openFollowFrom(rowEl, it, mode) {
  if (!(rowEl && rowEl.closest('#list .box')) && state.view === 'calendar' && it.due_at) state.calSel = it.due_at.slice(0, 10);
  ITEM_CACHE.set(it.id, it);
  state.followId = null;
  await openFollow(it.id, mode);
}

function itemMenu(it, rowEl) {
  const id = it.id;
  const press = (act, fallback) => async () => {
    const b = rowBtn(rowEl, act);
    if (b) b.click();
    else await fallback();
  };
  const setDue = async (due) => {
    const kind = !due ? 'none' : it.kind === 'none' ? 'remind' : it.kind;
    await invoke('update_item', { id, title: it.title, category: it.category, kind, dueAt: due || null, repeat: due ? null : '' });
    toast(due ? `已改到 ${fmtWhen({ kind, due_at: due.replace('T', ' ') + ':00' })}` : '已放进「待安排」');
  };
  const openEdit = async () => {
    if (rowBtn(rowEl, 'edit') && rowEl.closest('#list .box')) return rowBtn(rowEl, 'edit').click();
    // 日历格子里的：选中那天，在下面的列表里打开改时间
    if (state.view === 'calendar' && it.due_at) state.calSel = it.due_at.slice(0, 10);
    state.editing = id;
    state.titleEdit = null;
    await renderList();
    const el = listEl.querySelector(`.item[data-id="${id}"] .edit`);
    if (el) el.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  };
  const copy = async () => {
    try { await navigator.clipboard.writeText(it.title); } catch (e) {
      const t = document.createElement('textarea');
      t.value = it.title;
      document.body.appendChild(t);
      t.select();
      document.execCommand('copy');
      t.remove();
    }
    toast('已复制');
  };
  let delArmed = false;
  const del = {
    label: '删除', icon: 'trash', danger: true, keep: true,
    fn: async (b) => {
      if (!delArmed) {
        delArmed = true;
        b.querySelector('.ctx-l').textContent = '再点一下，确认删除';
        b.classList.add('armed');
        return;
      }
      closeCtx();
      try {
        undoableDelete(await invoke('delete_item', { id }), '已删除');
      } catch (err) { toast(String(err), true); }
    },
  };
  const detail = { label: '备注、子任务、附件', icon: 'note', kbd: 'D', fn: async () => {
    const b = rowBtn(rowEl, 'd-open');
    if (b && rowEl.closest('#list .box')) return b.click();
    await openEdit();
    state.editing = null;
    const r = listEl.querySelector(`.item[data-id="${id}"] [data-act="d-open"]`);
    if (r) r.click();
  } };
  if (it.done) {
    return [
      { label: '恢复成没完成', icon: 'undo', fn: press('reopen', () => invoke('reopen_item', { id })) },
      detail,
      { label: '复制文字', icon: 'text', fn: copy },
      { sep: true },
      del,
    ];
  }
  const cats = state.settings.categories;
  return [
    { label: '完成', icon: 'checkCircle', kbd: '空格', fn: press('done', () => invoke('complete_item', { id })) },
    { label: it.pinned ? '取消置顶' : '置顶', icon: 'pin', kbd: 'P', fn: press('pin', () => invoke('toggle_pin', { id })) },
    { sep: true },
    {
      label: '改时间', icon: 'clock', sub: [
        ...quickTimes().map(([l, v]) => ({ label: l, icon: 'clock', fn: () => setDue(v) })),
        { label: '选日期和时间…', icon: 'calendar', kbd: 'E', fn: openEdit },
        { sep: true },
        { label: '不定时间（放进待安排）', icon: 'inbox', fn: () => setDue('') },
      ],
    },
    { label: '已跟进…', icon: 'reply', kbd: 'F', fn: () => openFollowFrom(rowEl, it, 'follow') },
    { label: it.wait_on ? `等${it.wait_on}回复…` : '等回复…', icon: 'hourglass', kbd: 'W', fn: () => openFollowFrom(rowEl, it, 'wait') },
    { label: '推到明天', icon: 'arrowRight', kbd: 'T', fn: press('tomorrow', async () => { await invoke('snooze_item', { id, mode: 'tomorrow' }); toast('已推到明天'); }) },
    {
      label: '设分类', icon: 'layers', sub: [
        ...cats.map((c, i) => ({ label: c, dot: catColor(i), on: it.category === c, fn: async () => { await invoke('move_item', { id, to: 'cat:' + c }); toast(`已放进「${c}」`); } })),
        { sep: true },
        { label: '未分类', icon: 'layers', on: !it.category, fn: () => invoke('move_item', { id, to: 'cat:' }) },
      ],
    },
    prioMenu(it),
    { sep: true },
    { label: '改标题', icon: 'edit', fn: async () => {
      const t = rowEl && rowEl.closest('#list .box') ? rowEl.querySelector('[data-act="title"]') : null;
      if (t) return t.click();
      if (state.view === 'calendar' && it.due_at) state.calSel = it.due_at.slice(0, 10);
      state.titleEdit = id;
      state.editing = null;
      await renderList();
    } },
    detail,
    { label: '复制文字', icon: 'text', fn: copy },
    { sep: true },
    del,
  ];
}

function planMenu(lineEl) {
  const id = Number(lineEl.dataset.id);
  const l = state.planData && state.planData.lines.find((x) => x.id === id);
  if (!l) return null;
  const click = (sel) => () => { const b = lineEl.querySelector(sel); if (b) b.click(); };
  return [
    { label: l.done ? '取消划掉' : '做完了，划掉', icon: l.done ? 'undo' : 'checkCircle', fn: click('[data-act="plan-done"]') },
    { label: '改文字', icon: 'edit', fn: click('[data-act="plan-edit"]') },
    { label: l.remind_at ? '改提醒' : '设提醒', icon: 'bell', fn: click('[data-act="plan-remind"]') },
    { label: '复制文字', icon: 'text', fn: async () => { try { await navigator.clipboard.writeText(l.text); toast('已复制'); } catch (e) { toast(String(e), true); } } },
    { sep: true },
    { label: '删除这一行', icon: 'trash', danger: true, fn: click('[data-act="plan-del"]') },
  ];
}

document.addEventListener('contextmenu', (e) => {
  const t = e.target;
  // 输入框里保留系统菜单（剪切、复制、粘贴）
  if (t.closest && t.closest('input:not([readonly]), textarea, [contenteditable="true"]')) return;
  e.preventDefault();
  if (document.body.classList.contains('is-dragging')) return;
  const rowEl = t.closest('.item[data-id]');
  const chip = !rowEl && t.closest('.chip[data-id]');
  if (rowEl || chip) {
    const id = Number((rowEl || chip).dataset.id);
    const it = ITEM_CACHE.get(id);
    if (!it) return;
    return openCtx(itemMenu(it, rowEl), e.clientX, e.clientY, rowEl || chip);
  }
  const line = t.closest('.psec .pl[data-id]');
  if (line && !line.classList.contains('editing')) {
    const m = planMenu(line);
    if (m) return openCtx(m, e.clientX, e.clientY, line);
  }
  // 选中了文字：给个「复制」
  const sel = String(window.getSelection() || '').trim();
  if (sel) openCtx([{ label: '复制', icon: 'text', fn: () => navigator.clipboard.writeText(sel) }], e.clientX, e.clientY);
  else closeCtx();
});
document.addEventListener('mousedown', (e) => { if (ctx.el && !e.target.closest('.ctx-menu')) closeCtx(); });
document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && ctx.el) { e.stopPropagation(); closeCtx(); } }, true);
window.addEventListener('blur', closeCtx);
window.addEventListener('resize', closeCtx);
document.addEventListener('scroll', closeCtx, true);
