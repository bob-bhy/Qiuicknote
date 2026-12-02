// ---------- 周计划（照 Excel「本周工作台」：几栏，每栏若干行，做完划掉） ----------
// 用到 main.js 里的 state、invoke、listEl、renderHead、toast 等

const CODE_RE = /[A-Za-z0-9]+(?:-[A-Za-z0-9]+)+/g;
// 一行里的客户代号、单号，比如 JO-PINE、W2-ES-NORV-261019-JNP
function codesOf(text) {
  return (text.match(CODE_RE) || []).filter((c) => /[A-Za-z]/.test(c) && c.length >= 4).map((c) => c.toUpperCase());
}

function mondayOf(d) {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() - ((d.getDay() + 6) % 7));
}
function addDays(d, n) {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);
}
function isoWeek(d) {
  const t = new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()));
  const day = t.getUTCDay() || 7;
  t.setUTCDate(t.getUTCDate() + 4 - day);
  const y0 = new Date(Date.UTC(t.getUTCFullYear(), 0, 1));
  return Math.ceil(((t - y0) / 86400000 + 1) / 7);
}
const md = (d) => `${d.getMonth() + 1}月${d.getDate()}日`;

function planTitle(wk) {
  if (!wk) return '本周计划';
  const diff = Math.round((parseDt(wk.week + ' 00:00:00') - mondayOf(new Date())) / (7 * 86400000));
  return diff === 0 ? '本周计划' : diff === 1 ? '下周计划' : diff === -1 ? '上周计划' : '周计划';
}

// 标题栏：日期范围、完成进度、翻周
function planHeadExtra(wk) {
  if (!wk) return { sub: '', extra: '' };
  const mon = parseDt(wk.week + ' 00:00:00');
  const sub = `${md(mon)} – ${md(addDays(mon, 6))} · 第 ${isoWeek(mon)} 周`;
  const done = wk.lines.filter((l) => l.done).length;
  const total = wk.lines.length;
  let extra = '<div class="spacer"></div>';
  if (total) {
    const L = 2 * Math.PI * 8;
    extra += `<div class="progress" title="这周的计划完成了 ${done} / ${total} 项">
      <svg viewBox="0 0 20 20"><circle class="bg" cx="10" cy="10" r="8"/><circle class="fg" cx="10" cy="10" r="8" stroke-dasharray="${((done / total) * L).toFixed(2)} ${L.toFixed(2)}"/></svg>
      <span><b>${done}</b> / ${total}</span></div>`;
  }
  extra += `<div class="week-nav"><button class="btn sm ai-btn" data-act="plan-draft" title="${hasKey() ? '根据上周的计划、待办和最近记的事，起草这周的计划' : '按这周要做的待办列一份（设置 AI 后会写得更好）'}">${icon('sparkle')}AI 起草</button>
    ${wk.current ? '' : '<button class="btn sm" data-act="plan-this">回到本周</button>'}
    <button class="btn sm ${state.planHist ? 'on' : ''}" data-act="plan-hist" title="看以前每一周的计划和完成情况">${icon('clock')}历史</button>
    <button class="icon-btn" data-act="plan-prev" title="上一周">${icon('chevronLeft')}</button>
    <button class="icon-btn" data-act="plan-next" title="下一周">${icon('chevronRight')}</button></div>`;
  return { sub, extra };
}

function planBanner(wk) {
  if (!wk.current) return '';
  const total = wk.lines.length;
  const done = wk.lines.filter((l) => l.done).length;
  const n = new Date();
  const lateWeek = n.getDay() === 0 || n.getDay() === 6 || (n.getDay() === 5 && n.getHours() >= 17);
  if (!total) {
    return `<div class="banner info">${icon('target')}<div class="grow"><b>新的一周，先列一下这周的重点。</b>点每一栏右上角的 +，写完按回车接着写下一行；也可以从 Excel 复制一列，直接粘贴进来。${state.planDraft ? '' : ' <a data-act="plan-draft">让 AI 先起草一份</a>'}</div></div>`;
  }
  if (lateWeek) {
    return `<div class="banner info">${icon('checkCircle')}<div class="grow"><b>这周快结束了：</b>计划完成了 ${done} / ${total} 项。${done < total ? '没做完的，下周一会自动带到下周。' : '全部完成，辛苦了！'}</div></div>`;
  }
  if (wk.carried && localStorage.getItem('plan-carried-ok-' + wk.week) !== '1') {
    return `<div class="banner info">${icon('arrowRight')}<div class="grow">上周还有 <b>${wk.carried}</b> 项没做完，已经带到本周（标着「上周带来」）。不需要的删掉就行。 <a data-act="plan-carried-ok">知道了</a></div></div>`;
  }
  return '';
}

function remindLabel(s) {
  const d = parseDt(s);
  const now = new Date();
  const days = Math.round((new Date(d.getFullYear(), d.getMonth(), d.getDate()) - new Date(now.getFullYear(), now.getMonth(), now.getDate())) / 86400000);
  const day = days === 0 ? '今天' : days === 1 ? '明天' : days === 2 ? '后天' : days > 0 && days < 7 ? WD[d.getDay()] : `${d.getMonth() + 1}/${d.getDate()}`;
  return `${day} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

// 一行：左边打勾 + 文字（长了就换行），右边一小列弱化的信息（提醒时间、相关待办、来自待办）。
// 信息只用浅灰小字和小图标，不用彩色标签；鼠标移上去时换成「设提醒 / 删除」。
// 单号、客户代号整个不断行（不然会在「-」那里折成两半）
const codeWrap = (t) => esc(t).replace(CODE_RE, (c) => `<span class="code">${c}</span>`);

function planLine(l, related, wkCurrent) {
  const editing = state.planEdit === l.id;
  let meta = '';
  if (l.moved && !wkCurrent && !l.done) {
    // 往周没做完、已经带到下一周的：提醒和相关待办都看下一周的那一行
    meta = '<span class="from" title="这一行没做完，已经带到下一周">已带到下周</span>';
  } else if (!l.done) {
    if (l.carried) meta += l.carry_count >= 2 ? `<span class="from warn" title="已经连续 ${l.carry_count} 周没做完">拖了 ${l.carry_count} 周</span>` : '<span class="from" title="上周没做完，带到了这周">上周带来</span>';
    const rel = l.auto ? { n: 0 } : related(l);
    if (rel.n) meta += `<button class="tag" data-act="plan-related" data-code="${esc(rel.code)}" title="待办里提到 ${esc(rel.code)} 的有 ${rel.n} 条，点一下查看">${icon('layers')}${rel.n}</button>`;
    if (l.remind_at) {
      const od = parseDt(l.remind_at) < new Date();
      meta += `<button class="tag ${od ? 'red' : ''}" data-act="plan-remind" title="${od ? '提醒时间已过' : '到点会提醒你'}，点一下修改">${icon('bell')}${esc(remindLabel(l.remind_at))}</button>`;
    }
    if (l.auto === 1) meta += `<span class="from sync" title="来自待办：「待发货」这类分类里的待办自动同步过来的，两边打勾一起变">${icon('link')}</span>`;
  }
  const text = editing
    ? `<input class="plan-input" data-id="${l.id}" value="${esc(l.text)}" maxlength="200" />`
    : `<div class="pb" data-act="plan-edit" title="点一下修改"><span class="tx">${codeWrap(l.text)}</span></div>${meta ? `<span class="pmeta">${meta}</span>` : ''}`;
  let h = `<div class="pl ${l.done ? 'done' : ''} ${editing ? 'editing' : ''}" data-id="${l.id}">
    <button class="ck" data-act="plan-done" title="${l.done ? '取消划掉' : '做完了，划掉'}">${icon('check')}</button>${text}
    ${editing ? '' : `<span class="pacts"><button class="icon-btn xs" data-act="plan-remind" title="设提醒">${icon('bell')}</button><button class="icon-btn xs danger" data-act="plan-del" title="删除">${icon('trash')}</button></span>`}</div>`;
  if (state.planRemind === l.id) h += planRemindForm(l);
  return h;
}

function planRemindForm(l) {
  return `<div class="plan-remind" data-id="${l.id}">
    <div class="quick-times">${quickTimes().map(([lb, v]) => `<button class="mini" data-act="plan-qt" data-v="${v}">${lb}</button>`).join('')}</div>
    <div class="row2"><input name="due" type="datetime-local" value="${toInputDt(l.remind_at)}" />
      <button class="btn sm primary" data-act="plan-remind-save">${l.remind_at ? '改提醒' : '设提醒'}</button>
      ${l.remind_at && !l.auto ? '<button class="btn sm" data-act="plan-remind-clear">取消提醒</button>' : ''}
      <button class="btn sm ghost" data-act="plan-remind-cancel">关闭</button></div>
    <div class="hint">到点会和别的待办一样弹出提醒；在提醒里点「完成」，这一行也会划掉。</div>
  </div>`;
}

const newLine = () => '<div class="pl editing new"><span class="ck"></span><input class="plan-input" data-new="1" maxlength="200" placeholder="写一行，回车接着写下一行" /></div>';

async function renderPlan() {
  const tok = renderSeq;
  const wk = (state.planData = await invoke('plan_week', { week: state.planWeek }));
  if (tok !== renderSeq) return;
  renderHead();
  // 待办里提到同一个代号的
  const open = await invoke('list_items', { view: 'all', category: null, query: null });
  if (tok !== renderSeq) return;
  const hay = open.map((i) => ({ id: i.id, t: (i.title + ' ' + i.raw).toUpperCase() }));
  const related = (l) => {
    for (const code of codesOf(l.text)) {
      const n = hay.filter((i) => i.id !== l.item_id && i.t.includes(code)).length;
      if (n) return { code, n };
    }
    return { n: 0 };
  };
  if (state.planDraft && !state.planDraft.loading && state.planDraft.week !== wk.week) state.planDraft = null;
  let hist = '';
  if (state.planHist) {
    const list = await invoke('plan_history');
    if (tok !== renderSeq) return;
    hist = planHistPanel(list, wk.week);
  }
  let h = banners() + hist + planBanner(wk) + draftPanel() + '<div class="plan-grid">';
  for (const sec of wk.sections) {
    const lines = wk.lines.filter((l) => l.section === sec);
    const done = lines.filter((l) => l.done).length;
    const pn = state.planNew && state.planNew.section === sec ? state.planNew : null;
    const removed = !state.settings.plan_sections.includes(sec);
    const empty = !lines.length && !pn;
    h += `<div class="psec ${empty ? 'empty' : ''}" data-section="${esc(sec)}"><div class="psec-h"${empty ? ' data-act="plan-add"' : ''}><span class="nm">${esc(sec)}</span>
      ${lines.length ? `<span class="n">${done}<i>/</i>${lines.length}</span>` : ''}<span class="sp"></span>
      ${removed ? '<span class="n" title="设置里已经删掉了这一栏">已删除的栏目</span>' : lines.length ? `<span class="bar"><i style="width:${(done / lines.length) * 100}%"></i></span>` : ''}
      <button class="psec-add ${empty ? 'wide' : ''}" data-act="plan-add" title="在这一栏加一行">${icon('plus')}${empty ? '<span>加一行</span>' : ''}</button></div>`;
    if (lines.length || pn) h += '<div class="psec-b">';
    for (const l of lines) {
      h += planLine(l, related, wk.current);
      if (pn && pn.after === l.id) h += newLine();
    }
    if (pn && (pn.after == null || !lines.some((l) => l.id === pn.after))) h += newLine();
    if (lines.length || pn) h += '</div>';
    h += '</div>';
  }
  h += '</div>';
  setList(h);
  layoutPlan();
  const form = listEl.querySelector('.plan-remind');
  if (form) form.scrollIntoView({ block: 'nearest' });
  const inp = listEl.querySelector('.plan-input');
  if (inp) {
    inp.focus();
    inp.setSelectionRange(inp.value.length, inp.value.length);
  }
}

// ---------- 栏目排布：两列瀑布流 ----------
// 每一栏按自己的内容决定高度（空栏只有一行标题），再把各栏分到左右两列，让两列尽量一样高。
// 正在写、正在设提醒的时候不换列，免得栏目跳来跳去。窄窗口就排成一列。
const PLAN_GAP = 14;
let planRO = null;
function layoutPlan() {
  const grid = listEl.querySelector('.plan-grid');
  if (!grid) { if (planRO) { planRO.disconnect(); planRO = null; } return; }
  const cards = [...grid.children].filter((c) => c.classList.contains('psec'));
  const W = grid.clientWidth;
  if (!W || !cards.length) return;
  const cols = W >= 540 ? 2 : 1;
  const cw = cols === 2 ? (W - PLAN_GAP) / 2 : W;
  for (const c of cards) c.style.width = cw + 'px';
  const hs = cards.map((c) => c.offsetHeight);
  let assign;
  if (cols === 1) assign = cards.map(() => 0);
  else {
    const key = cards.map((c) => c.dataset.section).join('\n');
    const prev = state.planCols && state.planCols.key === key ? state.planCols.assign : null;
    const busy = state.planNew || state.planEdit || state.planRemind;
    assign = prev && busy ? prev : balanceCols(hs, prev);
    state.planCols = { key, assign };
  }
  const y = [0, 0];
  cards.forEach((c, i) => {
    const k = assign[i];
    c.style.left = k ? cw + PLAN_GAP + 'px' : '0px';
    c.style.top = y[k] + 'px';
    y[k] += hs[i] + PLAN_GAP;
  });
  grid.style.height = Math.max(0, Math.max(y[0], y[1]) - PLAN_GAP) + 'px';
  grid.classList.add('masonry');
  if (planRO) planRO.disconnect();
  planRO = new ResizeObserver(() => requestAnimationFrame(layoutPlan));
  planRO.observe(grid);
  cards.forEach((c) => planRO.observe(c));
}

// 把各栏分到两列：两列高度差最小；差不多的时候，第一栏在左、尽量照原来的顺序、尽量不动上一次的位置
function balanceCols(hs, prev) {
  const n = hs.length;
  const cost = (a) => {
    const t = [0, 0];
    a.forEach((k, i) => (t[k] += hs[i] + PLAN_GAP));
    return Math.abs(t[0] - t[1]);
  };
  if (n > 12) {
    const t = [0, 0];
    return hs.map((h) => { const k = t[1] < t[0] ? 1 : 0; t[k] += h + PLAN_GAP; return k; });
  }
  let best = null;
  let bestScore = Infinity;
  for (let m = 0; m < 1 << (n - 1); m++) {
    const a = [0];
    for (let i = 1; i < n; i++) a.push((m >> (i - 1)) & 1);
    // 顺序打乱一点扣一点分（左列 1、3，右列 2、4 这种最自然）
    const natural = a.reduce((s, k, i) => s + (k === i % 2 ? 0 : 1), 0);
    const score = cost(a) + natural * 6;
    if (score < bestScore) { bestScore = score; best = a; }
  }
  if (prev && prev.length === n && cost(prev) <= cost(best) + 48) return prev;
  return best;
}

// 历史周计划：有内容的每一周，按月份分组，点一下跳过去
function planHistPanel(list, viewing) {
  const cur = ymd(mondayOf(new Date()));
  if (!list.length) return `<div class="plan-hist"><div class="ph-empty">还没有以前的周计划。每周写的计划都会留在这里，随时翻回去看。</div></div>`;
  const total = list.reduce((a, w) => a + w.total, 0);
  const done = list.reduce((a, w) => a + w.done, 0);
  let h = `<div class="plan-hist"><div class="ph-top"><b>历史周计划</b><span class="muted">共 ${list.length} 周 · 完成 ${done} / ${total} 项（${total ? Math.round((done / total) * 100) : 0}%）</span>
    <span class="sp"></span><button class="icon-btn xs" data-act="plan-hist" title="收起">${icon('up')}</button></div><div class="ph-list">`;
  let month = '';
  for (const w of list) {
    const mon = parseDt(w.week + ' 00:00:00');
    const m = `${mon.getFullYear()} 年 ${mon.getMonth() + 1} 月`;
    if (m !== month) { month = m; h += `<div class="ph-month">${m}</div>`; }
    const p = w.total ? w.done / w.total : 0;
    const diff = Math.round((mon - parseDt(cur + ' 00:00:00')) / (7 * 86400000));
    const tag = diff === 0 ? '本周' : diff === -1 ? '上周' : diff === 1 ? '下周' : diff > 1 ? `${diff} 周后` : '';
    h += `<button class="ph-row ${w.week === viewing ? 'on' : ''}" data-act="plan-go" data-week="${w.week}">
      <span class="ph-d">${md(mon)} – ${md(addDays(mon, 6))}<i>第 ${isoWeek(mon)} 周${tag ? ' · ' + tag : ''}</i></span>
      <span class="ph-pv">${esc(w.preview.join('、'))}</span>
      <span class="bar"><i style="width:${(p * 100).toFixed(0)}%"></i></span><span class="ph-n ${w.done === w.total ? 'all' : ''}">${w.done} / ${w.total}</span></button>`;
  }
  return h + '</div></div>';
}

// 换掉列表内容时，正在编辑的输入框会失去焦点，这时候不算「点了别处」
let planRendering = false;
function setList(h) {
  planRendering = true;
  try { listEl.innerHTML = h; } finally { planRendering = false; }
}

const planWeekOf = () => state.planData.week;

async function planUndoDelete(id) {
  await invoke('plan_restore', { id });
  await renderPlan();
}

// 输入框：回车保存并接着写下一行；Esc 取消；点别处保存
async function commitPlanInput(input, how) {
  // 已经处理过，或者是重新显示列表时被换掉的旧输入框
  if (input.dataset.done || !input.isConnected) return;
  input.dataset.done = '1';
  const v = input.value.trim();
  const sec = input.closest('.psec').dataset.section;
  try {
    if (input.dataset.new) {
      const after = state.planNew ? state.planNew.after : null;
      state.planNew = null;
      if (v) {
        const ids = await invoke('plan_add', { week: planWeekOf(), section: sec, texts: [v], after });
        if (how === 'enter') state.planNew = { section: sec, after: ids[ids.length - 1] };
      }
    } else {
      const id = Number(input.dataset.id);
      state.planEdit = null;
      if (!v) {
        await invoke('plan_delete', { id });
        toast('已删除这一行', false, { action: { label: '撤销', fn: () => planUndoDelete(id) } });
      } else {
        if (v !== input.defaultValue.trim()) await invoke('plan_edit', { id, text: v });
        if (how === 'enter') state.planNew = { section: sec, after: id };
      }
    }
  } catch (err) {
    toast(String(err), true);
  }
  await renderPlan();
}

listEl.addEventListener('keydown', (e) => {
  if (!e.target.classList.contains('plan-input')) return;
  if (e.isComposing || e.keyCode === 229) return;
  if (e.key === 'Enter') { e.preventDefault(); commitPlanInput(e.target, 'enter'); }
  else if (e.key === 'Escape') {
    e.target.dataset.done = '1';
    state.planEdit = null;
    state.planNew = null;
    renderPlan();
  }
});
listEl.addEventListener('focusout', (e) => {
  if (planRendering || !e.target.classList.contains('plan-input')) return;
  commitPlanInput(e.target, 'blur');
});

// 从 Excel 复制一列粘贴进来：每行变成一条
listEl.addEventListener('paste', async (e) => {
  const input = e.target;
  if (!input.classList || !input.classList.contains('plan-input')) return;
  const text = (e.clipboardData || window.clipboardData).getData('text') || '';
  const parts = text.split(/\r?\n/).map((s) => s.replace(/\t+/g, ' ').trim()).filter(Boolean);
  if (parts.length < 2) return;
  e.preventDefault();
  input.dataset.done = '1';
  const sec = input.closest('.psec').dataset.section;
  const cur = input.value.trim();
  try {
    let ids;
    if (input.dataset.new) {
      const after = state.planNew ? state.planNew.after : null;
      ids = await invoke('plan_add', { week: planWeekOf(), section: sec, texts: cur ? [cur, ...parts] : parts, after });
    } else {
      const id = Number(input.dataset.id);
      let rest = parts;
      if (!cur) { await invoke('plan_edit', { id, text: parts[0] }); rest = parts.slice(1); }
      else if (cur !== input.defaultValue.trim()) await invoke('plan_edit', { id, text: cur });
      ids = await invoke('plan_add', { week: planWeekOf(), section: sec, texts: rest, after: id });
    }
    state.planEdit = null;
    state.planNew = { section: sec, after: ids.length ? ids[ids.length - 1] : null };
    toast(`粘贴了 ${parts.length} 行`);
  } catch (err) {
    toast(String(err), true);
  }
  await renderPlan();
});

// 计划页上的按钮（由 main.js 的点击处理转过来）
async function planAction(act, btn) {
  const lineEl = btn.closest('.pl[data-id], .plan-remind');
  const id = lineEl ? Number(lineEl.dataset.id) : null;
  const line = id && state.planData ? state.planData.lines.find((l) => l.id === id) : null;
  const mon = state.planData ? parseDt(state.planData.week + ' 00:00:00') : mondayOf(new Date());
  switch (act) {
    case 'plan-prev': case 'plan-next':
      state.planWeek = ymd(addDays(mon, act === 'plan-prev' ? -7 : 7));
      state.planNew = state.planEdit = state.planRemind = null;
      await renderList();
      return slideIn(listEl, act === 'plan-prev' ? -1 : 1);
    case 'plan-hist':
      state.planHist = !state.planHist;
      renderHead();
      return renderPlan();
    case 'plan-go':
      state.planWeek = btn.dataset.week === ymd(mondayOf(new Date())) ? null : btn.dataset.week;
      state.planNew = state.planEdit = state.planRemind = null;
      state.planHist = false;
      await renderList();
      $('scroll').scrollTop = 0;
      return;
    case 'plan-this': {
      const back = state.planData && state.planData.week > ymd(mondayOf(new Date()));
      state.planWeek = null;
      state.planNew = state.planEdit = state.planRemind = null;
      await renderList();
      return slideIn(listEl, back ? -1 : 1);
    }
    case 'plan-carried-ok':
      localStorage.setItem('plan-carried-ok-' + state.planData.week, '1');
      return renderPlan();
    case 'plan-add':
      state.planNew = { section: btn.closest('.psec').dataset.section, after: null };
      state.planEdit = null;
      return renderPlan();
    case 'plan-edit':
      state.planEdit = id;
      state.planNew = null;
      return renderPlan();
    case 'plan-done': {
      if (!line) return;
      const nowDone = !line.done;
      if (nowDone) { lineEl.classList.add('done', 'popping'); await new Promise((r) => setTimeout(r, 260)); }
      await invoke('plan_toggle', { id, done: nowDone });
      const left = state.planData.lines.filter((l) => !l.done && l.id !== id).length;
      if (nowDone) toast(left ? `划掉了 · 这周还剩 ${left} 项` : '这周的计划全部完成了！', false, { action: { label: '撤销', fn: async () => { await invoke('plan_toggle', { id, done: false }); } } });
      return renderPlan();
    }
    case 'plan-del':
      await invoke('plan_delete', { id });
      toast(line && line.auto ? '已从周计划拿掉，待办还在' : '已删除这一行', false, { action: { label: '撤销', fn: () => planUndoDelete(id) } });
      return renderPlan();
    case 'plan-remind':
      state.planRemind = state.planRemind === id ? null : id;
      return renderPlan();
    case 'plan-remind-cancel':
      state.planRemind = null;
      return renderPlan();
    case 'plan-qt':
      lineEl.querySelector('[name=due]').value = btn.dataset.v;
      return;
    case 'plan-remind-save': {
      const v = lineEl.querySelector('[name=due]').value;
      if (!v) return toast('请先选一个时间', true);
      const due = v.replace('T', ' ') + ':00';
      await invoke('plan_set_remind', { id, dueAt: due });
      state.planRemind = null;
      toast(`${fmtWhen({ kind: 'remind', due_at: due })} 会提醒你`, false, { icon: 'bell' });
      return renderPlan();
    }
    case 'plan-remind-clear':
      await invoke('plan_clear_remind', { id });
      state.planRemind = null;
      toast('已取消提醒');
      return renderPlan();
    case 'plan-related': {
      const code = btn.dataset.code;
      $('search').value = code;
      state.query = code;
      state.view = 'all';
      return refresh();
    }
  }
}
