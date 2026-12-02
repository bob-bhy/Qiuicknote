// ---------- 动画和交互：拖动改日期 / 排顺序、记完飞进左边栏、键盘操作、子任务进度环 ----------
// 用到 main.js 里的 state、invoke、listEl、sideEl、toast、refresh、completeItem 等

const reduceMotion = () => window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;

// 翻月份、翻周：新内容从翻的方向滑进来（dir = -1 往前翻，1 往后翻，0 只淡入）
function slideIn(el, dir) {
  if (!el || reduceMotion()) return;
  el.animate(
    [{ opacity: 0, transform: `translateX(${dir * 16}px)` }, { opacity: 1, transform: 'none' }],
    { duration: 260, easing: 'cubic-bezier(.16, 1, .3, 1)' },
  );
}

// 左边栏某一项的数字跳一下
function bumpNav(sel) {
  const nav = sideEl.querySelector(sel);
  if (!nav) return;
  const c = nav.querySelector('.count') || nav;
  c.classList.remove('bump');
  void c.offsetWidth;
  c.classList.add('bump');
}

// 刚记下的一条：从输入框「飞」到左边栏它所在的那一项，那一项的数字跳一下
function flyToNav(text, from, navSel) {
  const nav = sideEl.querySelector(navSel);
  if (!nav || !from || reduceMotion()) return bumpNav(navSel);
  const to = nav.getBoundingClientRect();
  const g = document.createElement('div');
  g.className = 'fly';
  g.textContent = text;
  document.body.appendChild(g);
  const w = g.offsetWidth;
  const x0 = from.left + 44;
  const y0 = from.top + from.height / 2 - 14;
  const x1 = to.left + to.width / 2 - w / 2;
  const y1 = to.top + to.height / 2 - 14;
  const mx = (x0 + x1) / 2;
  const my = Math.min(y0, y1) - 60;
  g.animate(
    [
      { transform: `translate(${x0}px, ${y0}px) scale(1)`, opacity: 0.95 },
      { transform: `translate(${mx}px, ${my}px) scale(.75)`, opacity: 0.9, offset: 0.45 },
      { transform: `translate(${x1}px, ${y1}px) scale(.3)`, opacity: 0 },
    ],
    { duration: 620, easing: 'cubic-bezier(.45,.05,.4,1)' },
  ).onfinish = () => { g.remove(); bumpNav(navSel); };
}

// 打勾以后：这一行收起来（高度慢慢变成 0），下面的往上补
function collapseRow(el) {
  if (reduceMotion()) return Promise.resolve();
  const h = el.offsetHeight;
  const a = el.animate(
    [
      { height: h + 'px', opacity: 1 },
      { height: '0px', opacity: 0, paddingTop: '0px', paddingBottom: '0px', borderTopWidth: '0px' },
    ],
    { duration: 240, easing: 'cubic-bezier(.65, 0, .35, 1)', fill: 'forwards' },
  );
  return new Promise((r) => { a.onfinish = r; });
}

// ---------- 子任务进度环 ----------
const ringPrev = new Map();
function ringSvg(done, total, id) {
  const L = 2 * Math.PI * 6;
  const prev = ringPrev.has(id) ? ringPrev.get(id) : done / total;
  return `<svg class="ring ${done === total ? 'full' : ''}" viewBox="0 0 16 16" data-ring="${id}" data-to="${(done / total) * L}" data-len="${L}">
    <circle class="bg" cx="8" cy="8" r="6"/><circle class="fg" cx="8" cy="8" r="6" stroke-dasharray="${(prev * L).toFixed(2)} ${L.toFixed(2)}"/></svg>`;
}
// 画好以后从上次的进度走到现在的；刚好全部勾完的闪一下
function animateRings(root) {
  for (const svg of root.querySelectorAll('svg[data-ring]')) {
    const id = Number(svg.dataset.ring);
    const L = Number(svg.dataset.len);
    const to = Number(svg.dataset.to);
    const fg = svg.querySelector('.fg');
    const was = ringPrev.get(id);
    ringPrev.set(id, to / L);
    if (was == null || Math.abs(was * L - to) < 0.01) continue;
    requestAnimationFrame(() => {
      fg.style.strokeDasharray = `${to.toFixed(2)} ${L.toFixed(2)}`;
      if (to >= L - 0.01) {
        const chip = svg.closest('.chip-btn') || svg;
        chip.classList.add('ring-flash');
        setTimeout(() => chip.classList.remove('ring-flash'), 900);
      }
    });
  }
}

// ---------- 拖动 ----------
// 待办：拖到左边栏的「今天」「未来」「待安排」「已完成」、某个分类，或者日历上的某一天
// 周计划：上下拖动调整顺序，也能拖到别的栏
const drag = { on: false };
let swallowClick = false;

function dragLabel(el) {
  if (el.classList.contains('pl')) return (el.querySelector('.tx') || el).textContent.trim();
  if (el.classList.contains('chip')) return el.textContent.trim();
  return (el.querySelector('.title') || el).textContent.trim();
}

listEl.addEventListener('pointerdown', (e) => {
  if (e.button !== 0 || e.pointerType === 'touch') return;
  const el = e.target.closest('.item[data-id], .chip[data-id], .pl[data-id]');
  if (!el || el.classList.contains('editing') || el.classList.contains('completing')) return;
  if (e.target.closest('button, input, textarea, select, a, .edit, .detail, .plan-remind')) return;
  if (el.classList.contains('item') && (state.editing === Number(el.dataset.id) || state.titleEdit === Number(el.dataset.id))) return;
  Object.assign(drag, { on: false, el, x: e.clientX, y: e.clientY, kind: el.classList.contains('pl') ? 'plan' : 'item', id: Number(el.dataset.id), target: null, ghost: null });
  window.addEventListener('pointermove', onDragMove);
  window.addEventListener('pointerup', onDragEnd, { once: true });
  window.addEventListener('pointercancel', cancelDrag, { once: true });
});

function startDrag() {
  drag.on = true;
  drag.el.classList.add('dragging');
  document.body.classList.add('is-dragging', drag.kind === 'plan' ? 'drag-plan' : 'drag-item');
  const g = document.createElement('div');
  g.className = 'drag-ghost';
  const many = drag.kind === 'item' && state.multi.size > 1 && state.multi.has(drag.id) ? state.multi.size : 0;
  g.innerHTML = `${icon(drag.kind === 'plan' ? 'target' : 'check')}<span>${esc(many ? `${many} 条待办` : dragLabel(drag.el).slice(0, 40))}</span>`;
  document.body.appendChild(g);
  drag.ghost = g;
  if (drag.kind === 'item') document.body.insertAdjacentHTML('beforeend', '<div class="drag-tip">拖到左边的「今天」「未来」「待安排」、某个分类，或日历上的一天</div>');
}

function clearMarks() {
  document.querySelectorAll('.drop-on, .drop-before, .drop-after').forEach((x) => x.classList.remove('drop-on', 'drop-before', 'drop-after'));
}

function findTarget(x, y) {
  const at = document.elementFromPoint(x, y);
  if (!at) return null;
  if (drag.kind === 'item') {
    const nav = at.closest('#side .nav[data-view], #side .nav.cat[data-cat]');
    if (nav) {
      const v = nav.dataset.view;
      if (nav.dataset.cat !== undefined) return { el: nav, to: 'cat:' + nav.dataset.cat, label: `分类「${nav.dataset.cat}」` };
      if (v === 'today') return { el: nav, to: 'today', label: '今天' };
      if (v === 'upcoming') return { el: nav, to: 'tomorrow', label: '明天' };
      if (v === 'later') return { el: nav, to: 'later', label: '待安排' };
      if (v === 'done') return { el: nav, to: 'done', label: '已完成' };
      return null;
    }
    const day = at.closest('.cal-day[data-date]');
    if (day) return { el: day, to: 'date:' + day.dataset.date, label: day.dataset.date };
    return null;
  }
  const line = at.closest('.psec .pl[data-id]');
  if (line && Number(line.dataset.id) !== drag.id) {
    const r = line.getBoundingClientRect();
    return { el: line, line, after: y > r.top + r.height / 2, section: line.closest('.psec').dataset.section };
  }
  const psec = at.closest('.psec');
  if (psec) return { el: psec, section: psec.dataset.section, end: true };
  return null;
}

function onDragMove(e) {
  if (!drag.el) return;
  if (!drag.on) {
    if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 6) return;
    startDrag();
  }
  drag.ghost.style.transform = `translate(${e.clientX + 12}px, ${e.clientY + 10}px)`;
  clearMarks();
  drag.target = findTarget(e.clientX, e.clientY);
  const t = drag.target;
  if (!t) return;
  if (t.line) t.line.classList.add(t.after ? 'drop-after' : 'drop-before');
  else t.el.classList.add('drop-on');
}

function cancelDrag() {
  window.removeEventListener('pointermove', onDragMove);
  clearMarks();
  if (drag.ghost) drag.ghost.remove();
  document.querySelectorAll('.drag-tip').forEach((x) => x.remove());
  if (drag.el) drag.el.classList.remove('dragging');
  document.body.classList.remove('is-dragging', 'drag-plan', 'drag-item');
  const was = drag.on;
  Object.assign(drag, { on: false, el: null, ghost: null });
  return was;
}

async function onDragEnd() {
  const t = drag.target;
  const { kind, id } = drag;
  const ghost = drag.ghost;
  const moved = drag.on;
  // 拖过的不再当成点击
  if (moved) { swallowClick = true; setTimeout(() => { swallowClick = false; }, 50); }
  if (moved && t && ghost && !reduceMotion()) {
    // 落下去：缩一下再消失
    const r = t.el.getBoundingClientRect();
    ghost.animate([{ opacity: 1 }, { transform: `translate(${r.left + 16}px, ${r.top + r.height / 2 - 12}px) scale(.4)`, opacity: 0 }], { duration: 220, easing: 'ease-in', fill: 'forwards' });
    drag.ghost = null;
    setTimeout(() => ghost.remove(), 240);
  }
  cancelDrag();
  if (!moved || !t) return;
  try {
    if (kind === 'item') await dropItem(id, t);
    else await dropLine(id, t);
  } catch (err) { toast(String(err), true); }
}

document.addEventListener('click', (e) => {
  if (swallowClick) { e.stopPropagation(); e.preventDefault(); swallowClick = false; }
}, true);

async function dropItem(id, t) {
  // 拖的是多选里的一条：选中的一起挪
  if (state.multi.size > 1 && state.multi.has(id)) {
    const ids = [...state.multi];
    clearMulti();
    if (t.to === 'done') { const c = await invoke('bulk_complete', { ids }); return toast(`完成了 ${c} 条`); }
    const c = await invoke('bulk_move', { ids, to: t.to });
    if (t.el.matches('#side .nav')) bumpNav(t.el.dataset.cat !== undefined ? `.nav.cat[data-cat="${CSS.escape(t.el.dataset.cat)}"]` : `.nav[data-view="${t.el.dataset.view}"]`);
    return toast(`${c} 条已放到${t.label}`);
  }
  if (t.to === 'done') {
    const el = listEl.querySelector(`.item[data-id="${id}"]`);
    if (el) return completeItem(el, id);
    await invoke('complete_item', { id });
    return toast('完成了');
  }
  const it = await invoke('move_item', { id, to: t.to });
  t.el.classList.add('drop-done');
  setTimeout(() => t.el.classList.remove('drop-done'), 600);
  if (t.el.matches('#side .nav')) bumpNav(t.el.dataset.cat !== undefined ? `.nav.cat[data-cat="${CSS.escape(t.el.dataset.cat)}"]` : `.nav[data-view="${t.el.dataset.view}"]`);
  flash(id);
  if (t.to.startsWith('cat:')) return toast(`已放进${t.label}`);
  if (t.to === 'later') return toast('已放进「待安排」');
  toast(`已改到 ${fmtWhen(it)}`);
}

async function dropLine(id, t) {
  let before = null;
  if (t.line) {
    if (!t.after) before = Number(t.line.dataset.id);
    else {
      const next = [...t.line.parentElement.querySelectorAll('.pl[data-id]')].find((x, i, a) => a[i - 1] === t.line);
      before = next ? Number(next.dataset.id) : null;
      if (before === id) return;
    }
  }
  await invoke('plan_move', { id, section: t.section, before });
  setTimeout(() => {
    const el = listEl.querySelector(`.pl[data-id="${id}"]`);
    if (el) { el.classList.add('flash'); setTimeout(() => el.classList.remove('flash'), 1500); }
  }, 150);
}

// ---------- 键盘：↑↓ 选一条，空格完成，T 推到明天，E 改时间，D 详情，P 置顶，Delete 删除 ----------
function visibleItems() {
  return [...listEl.querySelectorAll('.item[data-id]')].filter((x) => !x.classList.contains('completing'));
}
function markSel(scroll = true) {
  listEl.querySelectorAll('.item.sel').forEach((x) => x.classList.remove('sel'));
  if (state.sel == null) return;
  const el = listEl.querySelector(`.item[data-id="${state.sel}"]`);
  if (!el) { state.sel = null; return; }
  el.classList.add('sel');
  if (scroll) el.scrollIntoView({ block: 'nearest', behavior: reduceMotion() ? 'auto' : 'smooth' });
}

document.addEventListener('keydown', async (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey || e.isComposing) return;
  if (e.target.closest && e.target.closest('input, textarea, select, [contenteditable]')) return;
  if (['settings', 'review', 'plan'].includes(state.view) && !state.query) return;
  const items = visibleItems();
  if (!items.length) return;
  const k = e.key;
  const idx = items.findIndex((x) => Number(x.dataset.id) === state.sel);
  if (k === 'ArrowDown' || k === 'j' || k === 'ArrowUp' || k === 'k') {
    e.preventDefault();
    const down = k === 'ArrowDown' || k === 'j';
    const n = idx < 0 ? (down ? 0 : items.length - 1) : Math.max(0, Math.min(items.length - 1, idx + (down ? 1 : -1)));
    state.sel = Number(items[n].dataset.id);
    return markSel();
  }
  if (idx < 0) return;
  const el = items[idx];
  const id = state.sel;
  const press = (act) => { const b = el.querySelector(`[data-act="${act}"]`); if (b) b.click(); };
  const key = k.toLowerCase();
  if (k === 'Escape') { state.sel = null; return markSel(false); }
  if (k === ' ' || key === 'x') {
    e.preventDefault();
    const next = items[idx + 1] || items[idx - 1];
    state.sel = next ? Number(next.dataset.id) : null;
    if (el.classList.contains('done')) press('reopen');
    else await completeItem(el, id);
    return;
  }
  if (key === 't' && !el.classList.contains('done')) { e.preventDefault(); return press('tomorrow'); }
  if (key === 'e') { e.preventDefault(); return press('edit'); }
  if (key === 'f' && !el.classList.contains('done')) { e.preventDefault(); return press('fu-follow'); }
  if (key === 'w' && !el.classList.contains('done')) { e.preventDefault(); return press('fu-wait'); }
  if (key === 'd' || k === 'Enter') { e.preventDefault(); return press('d-open'); }
  if (key === 'p' && !el.classList.contains('done')) { e.preventDefault(); return press('pin'); }
  if (k === 'Delete' || k === 'Backspace') { e.preventDefault(); return press('del'); }
});

// 鼠标点了某一条，也算选中它（方便接着用键盘）
listEl.addEventListener('mousedown', (e) => {
  const el = e.target.closest('.item[data-id]');
  if (el) { state.sel = Number(el.dataset.id); markSel(false); }
});
