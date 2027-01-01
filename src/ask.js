// ---------- 一句话改待办、随口问（主窗口和快捷键输入框共用） ----------
// 用到 util.js 里的 esc、icon、fmtWhen、parseDt，以及各窗口自己定义的 invoke

// 输入时提示：回车以后会做什么
function intentPreview(kind) {
  if (kind === 'edit') return `${icon('edit')}<span>回车：找出要改的待办，你确认后再改</span>`;
  if (kind === 'ask') return `${icon('search')}<span>回车：在你的记录里查一查</span>`;
  return '';
}

function askChangeDesc(c) {
  const arrow = icon('arrowRight');
  switch (c.action) {
    case 'due': return `<span class="was">${esc(fmtWhen(c.item))}</span>${arrow}<b>${esc(fmtWhen({ kind: c.kind, due_at: c.due_at }))}</b>`;
    case 'someday': return `<span class="was">${esc(fmtWhen(c.item))}</span>${arrow}<b>待安排</b>`;
    case 'done': return '<b class="ok">标记完成</b>';
    case 'rename': return `${arrow}<b>${esc(c.title)}</b>`;
    case 'delete': return '<b class="danger">删除</b>';
  }
  return '';
}

function askShortDay(s) {
  const d = parseDt(s);
  return d ? `${d.getMonth() + 1}月${d.getDate()}日` : '';
}

// box：放面板的元素。opt.onNew(raw) 记成新的一条；opt.onApplied(changes) 改好以后；
// opt.onReveal(item) 点了回答里的某条待办（不传就不能点）；opt.onResize() 面板高度变了
function askPanel(box, opt = {}) {
  let cur = null;
  const resize = () => opt.onResize && opt.onResize();

  function render() {
    if (!cur) { box.innerHTML = ''; return resize(); }
    const q = `<span class="q">${esc(cur.raw)}</span>`;
    if (cur.loading) {
      box.innerHTML = `<div class="ask-panel loading">${icon('sparkle')}<span>${cur.kind === 'edit' ? '正在找要改的待办…' : '正在翻你的记录…'}</span></div>`;
    } else if (cur.error) {
      box.innerHTML = `<div class="ask-panel"><p class="ap-note err">${esc(cur.error)}</p>
        <div class="ap-f"><button class="btn sm ghost" data-aa="new">记成新的一条</button><button class="btn sm ghost" data-aa="close">关闭</button></div></div>`;
    } else if (cur.kind === 'edit') {
      const o = cur.out;
      const n = cur.picked.size;
      const del = o.changes.some((c, i) => cur.picked.has(i) && c.action === 'delete');
      const rows = o.changes.map((c, i) => `<label class="ap-row"><input type="checkbox" data-ci="${i}" ${cur.picked.has(i) ? 'checked' : ''} />
        <span class="ap-t">${esc(c.item.title)}</span><span class="ap-ch">${askChangeDesc(c)}</span></label>`).join('');
      box.innerHTML = `<div class="ask-panel">
        <div class="ap-h">${icon('edit')}<b>修改待办</b>${q}<span class="sp"></span><span class="sub">${o.ai ? 'AI 理解的 · ' : ''}确认后才会改</span></div>
        ${o.note ? `<p class="ap-note">${esc(o.note)}</p>` : ''}
        ${rows ? `<div class="ap-rows">${rows}</div>` : ''}
        <div class="ap-f">
          ${o.changes.length ? `<button class="btn sm primary${del ? ' danger' : ''}" data-aa="apply" ${n ? '' : 'disabled'}>${del ? '确认删除' : '确认修改'}${n > 1 ? ` ${n} 条` : ''}</button>` : ''}
          <button class="btn sm ghost" data-aa="new">不是改，是新记一条</button>
          <button class="btn sm ghost" data-aa="close">取消</button>
          ${o.changes.length ? '<span class="hint">回车确认</span>' : ''}
        </div></div>`;
    } else {
      const o = cur.out;
      const list = o.items.slice(0, 6).map((i) => `<div class="ap-it${i.done ? ' done' : isOverdue(i) ? ' late' : ''}${opt.onReveal ? ' link' : ''}" data-ii="${i.id}">
        ${icon(i.done ? 'checkCircle' : 'clock')}<span class="t">${esc(i.title)}</span>
        <span class="w">${i.done ? '完成于 ' + askShortDay(i.done_at) : esc(isOverdue(i) ? overdueText(i) : fmtWhen(i))}</span></div>`).join('');
      const more = o.items.length > 6 ? `<div class="ap-more">还有 ${o.items.length - 6} 条</div>` : '';
      box.innerHTML = `<div class="ask-panel">
        <div class="ap-h">${icon('sparkle')}${q}<span class="sp"></span><span class="sub">${o.ai ? 'AI 回答' : '按你的记录汇总'}</span></div>
        <p class="ap-ans">${esc(o.answer)}</p>
        ${list ? `<div class="ap-items">${list}${more}</div>` : ''}
        <div class="ap-f"><button class="btn sm ghost" data-aa="new">不是问，是新记一条</button><button class="btn sm ghost" data-aa="close">关闭</button></div></div>`;
    }
    resize();
  }

  async function start(kind, raw) {
    const me = { kind, raw, loading: true };
    cur = me;
    render();
    try {
      const out = await invoke(kind === 'edit' ? 'edit_propose' : 'ask_question', { raw });
      if (cur !== me) return;
      me.out = out;
      if (kind === 'edit') me.picked = new Set(out.changes.map((c, i) => (c.pick ? i : -1)).filter((i) => i >= 0));
    } catch (err) {
      if (cur !== me) return;
      me.error = String(err);
    }
    me.loading = false;
    render();
  }

  async function apply() {
    if (!cur || cur.kind !== 'edit' || !cur.out || !cur.picked.size || cur.applying) return false;
    cur.applying = true;
    const changes = cur.out.changes.filter((_, i) => cur.picked.has(i));
    let token = null;
    try {
      token = await invoke('edit_apply', {
        changes: changes.map((c) => ({ id: c.item.id, action: c.action, kind: c.kind, due_at: c.due_at, title: c.title })),
      });
    } catch (err) {
      cur.applying = false;
      cur.error = String(err);
      render();
      return false;
    }
    close();
    if (opt.onApplied) opt.onApplied(changes, token);
    return true;
  }

  function close() {
    cur = null;
    render();
  }

  box.addEventListener('click', (e) => {
    const b = e.target.closest('[data-aa]');
    if (b) {
      const a = b.dataset.aa;
      if (a === 'apply') apply();
      else if (a === 'close') close();
      else if (a === 'new') {
        const raw = cur && cur.raw;
        close();
        if (raw && opt.onNew) opt.onNew(raw);
      }
      return;
    }
    const it = e.target.closest('[data-ii]');
    if (it && opt.onReveal && cur && cur.out) {
      const item = cur.out.items.find((i) => String(i.id) === it.dataset.ii);
      if (item) opt.onReveal(item);
    }
  });
  box.addEventListener('change', (e) => {
    const i = e.target.dataset && e.target.dataset.ci;
    if (i === undefined || !cur || !cur.picked) return;
    if (e.target.checked) cur.picked.add(Number(i));
    else cur.picked.delete(Number(i));
    render();
  });

  return {
    start,
    apply,
    close,
    get state() { return cur; },
    // 面板开着、可以按回车确认修改
    canApply() { return !!(cur && cur.kind === 'edit' && cur.out && cur.picked.size); },
  };
}

// 改完以后的撤销：把改之前的样子改回去；删除的按编号恢复
function undoChanges(changes, token) {
  return async () => {
    if (token) await invoke('undo_delete', { token });
    for (const c of changes) {
      const o = c.item;
      if (c.action === 'delete') continue;
      if (c.action === 'done') await invoke('reopen_item', { id: o.id });
      else await invoke('update_item', { id: o.id, title: o.title, category: o.category, kind: o.kind, dueAt: o.kind === 'none' ? null : o.due_at, repeat: o.repeat || '' });
    }
  };
}

function changedText(changes) {
  if (changes.length > 1) return `改好了 ${changes.length} 条`;
  const c = changes[0];
  const t = c.item.title.length > 14 ? c.item.title.slice(0, 14) + '…' : c.item.title;
  switch (c.action) {
    case 'due': return `「${t}」改到 ${fmtWhen({ kind: c.kind, due_at: c.due_at })}`;
    case 'someday': return `「${t}」放进了待安排`;
    case 'done': return `「${t}」已完成`;
    case 'rename': return '标题改好了';
    case 'delete': return `「${t}」已删除`;
  }
  return '改好了';
}
