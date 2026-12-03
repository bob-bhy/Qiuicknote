// ---------- 拆成多条（0.24.0 的 AI 收件箱；0.26.0 起收进记待办的输入框下面，左栏不再单独一项） ----------
// 一次贴进来一大段（脑子里的好几件事、客户邮件、WhatsApp 聊天），拆成一条条待办，确认一下一次保存。
// 输入框里粘贴好几行、或者打了一长段像是好几件事时，在输入框下面展开；列表还在下面，不用换页面。
// 用到 main.js 里的 state、invoke、toast、go、renderSide、refresh、hasKey 等

state.inbox = { open: false, text: '', loading: false, drafts: null, ai: false, note: '', saved: null };
const ibBox = $('inbox-box');

const IB_EXAMPLE = 'Kevin 的美国项目还在等当地报价，明天找货代问一下 DDP 成本。法国客户 Nicolas 的许可周五跟进激活情况。约旦客户已经在和承包商谈判了，记得问他需要 SR 还是 LR。周末有空研究一下 WhatsApp 的数据导出。';

function ibWhen(d) {
  if (d.kind === 'none' || !d.due) return '';
  return toInputDt(d.due);
}

function ibRow(d, i) {
  const cats = state.settings.categories;
  const catOpts = `<option value="">不分类</option>` + cats.map((c) => `<option value="${esc(c)}" ${c === d.category ? 'selected' : ''}>${esc(c)}</option>`).join('');
  const prioOpts = [['', '不标优先级'], ['high', '高'], ['mid', '中'], ['low', '低']].map(([v, l]) => `<option value="${v}" ${v === d.prio ? 'selected' : ''}>${l}</option>`).join('');
  const kindOpts = [['remind', '到点提醒'], ['deadline', '截止'], ['none', '不定时间']].map(([v, l]) => `<option value="${v}" ${v === d.kind ? 'selected' : ''}>${l}</option>`).join('');
  const color = d.category && catIndex(d.category) >= 0 ? catColor(catIndex(d.category)) : 'var(--faint)';
  return `<div class="ib-row ${d.sel ? '' : 'off'}" data-i="${i}">
    <button class="ib-pick" data-act="ib-pick" title="${d.sel ? '这条不要' : '要这条'}">${icon('check')}</button>
    <div class="grow">
      <input class="ib-title" data-f="title" value="${esc(d.title)}" maxlength="200" spellcheck="false" />
      <div class="ib-meta">
        <select class="ib-sel" data-f="kind" title="时间">${kindOpts}</select>
        ${d.kind === 'none' ? '<span class="ib-none">放进「未来 · 待安排」</span>' : `<input type="datetime-local" class="ib-due" data-f="due" value="${ibWhen(d)}" />`}
        ${d.suggested && d.kind !== 'none' ? `<span class="ib-sug" title="原话没说时间，AI 建议的">${icon('sparkle')}建议</span>` : ''}
        ${d.repeat ? `<span class="rep">${icon('repeat')}${esc(repeatLabel(d.repeat))}</span>` : ''}
        <span class="ib-cat"><i class="dot" style="--c:${color}"></i><select class="ib-sel" data-f="category" title="分类">${catOpts}</select></span>
        <select class="ib-sel ib-prio p-${d.prio || 'none'}" data-f="prio" title="优先级">${prioOpts}</select>
      </div>
      ${d.source && d.source !== d.title ? `<div class="ib-src" title="原话">${icon('text')}${esc(d.source)}</div>` : ''}
    </div>
    <button class="icon-btn xs" data-act="ib-del" title="删掉这条">${icon('x')}</button>
  </div>`;
}

async function renderInbox() {
  const ib = state.inbox;
  if (!ib.open) { ibBox.innerHTML = ''; return; }
  const ai = hasKey();
  const first = !ibBox.firstElementChild;
  let h = `<div class="inbox inline ${first ? 'reveal' : ''}">
    <div class="ib-top">${icon('sparkle')}<b>拆成多条</b><span class="sub">一大段话、客户邮件、聊天记录，拆成一条条待办，确认一下再保存</span><span class="sp"></span>
      <button class="icon-btn xs" data-act="ib-close" title="收起（Esc）">${icon('x')}</button></div>
    <div class="ib-in ${ib.loading ? 'busy' : ''}">
      <textarea id="ib-text" spellcheck="false" placeholder="把脑子里的事一股脑写下来，或者贴一封客户邮件、一段 WhatsApp / 微信聊天。比如：\n${IB_EXAMPLE}">${esc(ib.text)}</textarea>
      <div class="ib-f">
        <span class="hint">${ai ? `${icon('sparkle')}AI 会找出里面要做的事，寒暄、签名不记` : '还没设置 AI：按句子拆，每句照常认时间。<a data-act="go-settings">设置 AI</a> 后邮件、聊天也能拆'}</span>
        <span class="sp"></span>
        ${ib.text ? '<button class="btn sm ghost" data-act="ib-clear">清空</button>' : '<button class="btn sm ghost" data-act="ib-example">填个例子</button>'}
        <button class="btn sm primary" data-act="ib-split" ${ib.loading ? 'disabled' : ''}>${ib.loading ? (ai ? 'AI 正在拆…' : '正在拆…') : `${ib.drafts ? '重新拆' : '拆成待办'} <span class="k">${IS_MAC ? '⌘' : 'Ctrl'}+回车</span>`}</button>
      </div>
    </div>`;
  if (ib.drafts) {
    const n = ib.drafts.filter((d) => d.sel).length;
    if (!ib.drafts.length) {
      h += `<div class="empty small">${icon('inbox')}<div class="t1">没找到要做的事</div><div>换个说法，或者写清楚要做什么</div></div>`;
    } else {
      h += `<div class="ib-res">
        <div class="ib-h"><b>拆出 ${ib.drafts.length} 条</b><span class="sub">${ib.ai ? `${icon('sparkle')}AI 整理的，标题、时间、分类都能改` : esc(ib.note || '按句子拆的')}</span><span class="sp"></span>
          <button class="btn sm ghost" data-act="ib-all">${n === ib.drafts.length ? '全不选' : '全选'}</button></div>
        <div class="box ib-list">${ib.drafts.map(ibRow).join('')}</div>
        <div class="ib-foot"><button class="btn primary" data-act="ib-save" ${n ? '' : 'disabled'}>保存 ${n} 条</button>
          <button class="btn ghost" data-act="ib-close">不要了</button>
          <span class="hint">保存后照常提醒；以后在列表里还能改</span></div>
      </div>`;
    }
  }
  ibBox.innerHTML = h + '</div>';
  const ta = $('ib-text');
  if (ta && !ib.drafts && !ib.loading && document.activeElement !== ta) ta.focus();
}

function ibDraftsFrom(items) {
  return items.map((d) => ({ ...d, due: d.due_at, sel: true }));
}

async function inboxSplit() {
  const ib = state.inbox;
  const ta = $('ib-text');
  if (ta) ib.text = ta.value;
  if (!ib.text.trim()) { toast('先写点什么', true); if (ta) ta.focus(); return; }
  ib.loading = true;
  ib.saved = null;
  await renderInbox();
  try {
    const r = await invoke('inbox_split', { text: ib.text });
    ib.drafts = ibDraftsFrom(r.items);
    ib.ai = r.ai;
    ib.note = r.note;
  } catch (e) {
    toast(String(e), true);
  } finally {
    ib.loading = false;
    if (ib.open) {
      await renderInbox();
      const first = ibBox.querySelector('.ib-res');
      if (first && !reduceMotion()) first.animate([{ opacity: 0, transform: 'translateY(6px)' }, { opacity: 1, transform: 'none' }], { duration: 260, easing: 'cubic-bezier(.16, 1, .3, 1)' });
    }
  }
}

// 保存以后说一声都放到哪了：今天 2 条、明天 1 条、待安排 1 条
function whereText(list) {
  const today = ymd(new Date());
  const tm = ymd(new Date(Date.now() + 86400000));
  const m = new Map();
  for (const d of list) {
    const day = d.kind === 'none' || !d.due ? '待安排' : d.due.slice(0, 10) <= today ? '今天' : d.due.slice(0, 10) === tm ? '明天' : '以后';
    m.set(day, (m.get(day) || 0) + 1);
  }
  return ['今天', '明天', '以后', '待安排'].filter((k) => m.has(k)).map((k) => `${k} ${m.get(k)} 条`).join('、');
}

async function inboxSave() {
  const ib = state.inbox;
  const list = (ib.drafts || []).filter((d) => d.sel && d.title.trim());
  if (!list.length) return;
  const items = list.map((d) => ({
    title: d.title.trim(), source: d.source || '', kind: d.kind, due_at: d.kind === 'none' ? null : (d.due || null),
    category: d.category || '', prio: d.prio || '', repeat: d.repeat || '',
  }));
  const ids = await invoke('inbox_save', { items });
  ib.saved = { ids, where: whereText(list), text: ib.text, drafts: ib.drafts, ai: ib.ai, note: ib.note };
  Object.assign(ib, { open: false, text: '', drafts: null });
  await renderInbox();
  // 记好了：收起来，列表里能看到刚记的
  await refresh();
  toast(`记好了 ${ids.length} 条：${ib.saved.where}`, false, { action: { label: '撤销', fn: inboxUndo } });
}

async function inboxUndo() {
  const ib = state.inbox;
  const s = ib.saved;
  if (!s) return;
  await invoke('delete_items', { ids: s.ids });
  Object.assign(ib, { open: true, text: s.text, drafts: s.drafts, ai: s.ai, note: s.note, saved: null });
  await renderInbox();
  toast('已撤销，可以改一改再保存');
}

function closeInbox() {
  Object.assign(state.inbox, { open: false, text: '', drafts: null, loading: false });
  renderInbox();
  quick.focus();
}

// 从输入框、快捷键记录框过来的一段话：在输入框下面展开，直接拆
async function openInbox(text, auto = true) {
  Object.assign(state.inbox, { open: true, text: text || '', drafts: null, saved: null });
  // 当前页面没有输入框的（周计划、回顾、设置……），回到「今天」
  if ($('composer').classList.contains('hidden')) await go('today');
  await renderInbox();
  ibBox.scrollIntoView({ block: 'nearest', behavior: reduceMotion() ? 'auto' : 'smooth' });
  if (auto && text && text.trim()) await inboxSplit();
}

async function inboxAction(act, btn) {
  const ib = state.inbox;
  const rowEl = btn.closest('.ib-row');
  const i = rowEl ? Number(rowEl.dataset.i) : -1;
  switch (act) {
    case 'ib-split': return inboxSplit();
    case 'ib-clear':
      Object.assign(ib, { text: '', drafts: null, saved: null });
      await renderInbox();
      return $('ib-text').focus();
    case 'ib-example':
      ib.text = IB_EXAMPLE;
      return renderInbox();
    case 'ib-pick':
      ib.drafts[i].sel = !ib.drafts[i].sel;
      return renderInbox();
    case 'ib-del':
      ib.drafts.splice(i, 1);
      return renderInbox();
    case 'ib-all': {
      const all = ib.drafts.every((d) => d.sel);
      ib.drafts.forEach((d) => { d.sel = !all; });
      return renderInbox();
    }
    case 'ib-save':
      btn.disabled = true;
      try { await inboxSave(); } catch (e) { btn.disabled = false; toast(String(e), true); }
      return;
    case 'ib-undo': return inboxUndo();
    case 'ib-close': return closeInbox();
  }
}

// 改标题、时间、分类、优先级：记进 state，不重画（免得打断输入）；换了「不定时间」这种要重画
ibBox.addEventListener('input', (e) => {
  if (e.target.id === 'ib-text') { state.inbox.text = e.target.value; return; }
  const rowEl = e.target.closest('.ib-row');
  if (!rowEl || !e.target.dataset.f) return;
  const d = state.inbox.drafts[Number(rowEl.dataset.i)];
  const f = e.target.dataset.f;
  if (f === 'title') d.title = e.target.value;
  else if (f === 'due') { d.due = e.target.value || null; d.suggested = false; }
});
ibBox.addEventListener('change', (e) => {
  const rowEl = e.target.closest('.ib-row');
  if (!rowEl || !e.target.dataset.f) return;
  const d = state.inbox.drafts[Number(rowEl.dataset.i)];
  const f = e.target.dataset.f;
  const v = e.target.value;
  if (f === 'kind') {
    d.kind = v;
    if (v !== 'none' && !d.due) {
      const t = new Date(Date.now() + 86400000);
      d.due = `${ymd(t)} ${v === 'deadline' ? '18' : '09'}:00:00`;
    }
    renderInbox();
  } else if (f === 'category' || f === 'prio') {
    d[f] = v;
    renderInbox();
  } else if (f === 'due') {
    d.due = v || null;
    if (!v) { d.kind = 'none'; renderInbox(); }
  }
});
ibBox.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && !e.isComposing) {
    e.preventDefault();
    e.stopPropagation();
    closeInbox();
    return;
  }
  if (e.target.id === 'ib-text' && e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
    e.preventDefault();
    inboxSplit();
  } else if (e.target.classList.contains('ib-title') && e.key === 'Enter' && !e.isComposing && e.keyCode !== 229) {
    e.preventDefault();
    const next = e.target.closest('.ib-row').nextElementSibling;
    if (next) next.querySelector('.ib-title').focus();
    else e.target.blur();
  }
});

// 主窗口输入框里粘贴了好几行：在输入框下面直接拆开
quick.addEventListener('paste', (e) => {
  const text = (e.clipboardData || window.clipboardData).getData('text') || '';
  if (text.split(/\r?\n/).filter((l) => l.trim()).length < 2) return;
  e.preventDefault();
  quick.value = '';
  previewEl.innerHTML = '';
  openInbox(text, true);
});

listen('open-inbox', (e) => openInbox(e.payload, true));
