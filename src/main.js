// 包一层：记下还有几个后台调用没回来（自检用它判断界面是不是已经画完，Mac 跑机慢，不能只靠固定等待）
const invoke = (cmd, args) => {
  window.__qnInflight = (window.__qnInflight || 0) + 1;
  const p = window.__TAURI__.core.invoke(cmd, args);
  const dec = () => { window.__qnInflight--; };
  p.then(dec, dec);
  return p;
};
const { listen } = window.__TAURI__.event;

const VIEWS = [
  ['today', '今天', 'sun'],
  ['next7', '未来7天', 'week7'],
  ['plan', '本周计划', 'target'],
  ['upcoming', '未来', 'upcoming'],
  ['calendar', '日历', 'calendar'],
  ['all', '全部待办', 'layers'],
  ['done', '已完成', 'checkCircle'],
];
function greeting() {
  const h = new Date().getHours();
  return h < 5 ? '夜深了，早点休息' : h < 11 ? '早上好' : h < 13 ? '中午好' : h < 18 ? '下午好' : '晚上好';
}
const SUBTITLE = {
  today: () => { const d = new Date(); return `${d.getMonth() + 1}月${d.getDate()}日 ${WD[d.getDay()]} · ${greeting()}`; },
  next7: () => { const a = new Date(); const b = new Date(a.getFullYear(), a.getMonth(), a.getDate() + 6); return `今天到 ${b.getMonth() + 1}月${b.getDate()}日，一天一天排好`; },
  upcoming: () => '明天及以后的待办按日期排好；还没定时间的在最后「待安排」',
  later: () => '还没定时间的待办都在这里，想好时间再设置',
  all: () => '所有没完成的待办',
  done: () => '最近完成的事',
};
const PROVIDERS = [
  ['deepseek', 'DeepSeek'],
  ['qwen', '通义千问'],
  ['glm', '智谱 GLM'],
  ['openai', 'OpenAI'],
  ['gemini', 'Gemini'],
];
const KEY_LINKS = {
  deepseek: 'https://platform.deepseek.com/api_keys',
  qwen: 'https://bailian.console.aliyun.com/',
  glm: 'https://open.bigmodel.cn/usercenter/apikeys',
  openai: 'https://platform.openai.com/api-keys',
  gemini: 'https://aistudio.google.com/apikey',
};
// 各家最新的模型（2026 年 11 月）。整理一句话用快的就够了；想要更准可以选最强的。
const MODEL_SUGGEST = {
  deepseek: [['deepseek-flash', 'V4.1 Flash · 推荐'], ['deepseek-v4-pro', 'V4 Pro · 最强']],
  qwen: [['qwen3.8-flash', 'Qwen3.8 Flash · 推荐'], ['qwen4-max', 'Qwen4 Max · 最强']],
  glm: [['glm-5.3-flash', 'GLM-5.3 Flash · 推荐'], ['glm-5.3', 'GLM-5.3 · 最强']],
  openai: [['gpt-6.2-sol', 'GPT-6.2 Sol · 推荐'], ['gpt-6-luna', 'GPT-6 Luna · 最便宜'], ['gpt-6.2-astra', 'GPT-6.2 Astra · 最强']],
  gemini: [['gemini-4-hydrogen', 'Gemini 4 Hydrogen · 推荐，有免费额度'], ['gemini-4-carbon', 'Gemini 4 Carbon · 最强，需付费']],
};

const state = {
  view: 'today', category: '', query: '', settings: null, counts: null,
  editing: null, titleEdit: null, confirmDel: null, flashId: null,
  catEdit: null, catAdding: false, catConfirmDel: null,
  update: null, updating: false, updateMsg: '', hotkeyError: null,
  calMonth: null, calSel: null, models: {},
  stats: null, heatMode: 'created', justCleared: false,
  planWeek: null, planData: null, planNew: null, planEdit: null, planRemind: null,
  // AI 助手：今日简报、起草周计划的面板
  brief: null, planDraft: null,
  // 0.10：今日聚焦、周 / 月回顾、全局搜索
  sel: null, flipId: null,
  focus: null, revPeriod: null, revMore: false, revData: null, searchScope: 'all', searchMore: false, searchData: null,
  // 0.21：多选（批量完成、移动、删除）
  multi: new Set(), multiAnchor: null, selectMode: false, bulkArmed: null, clearArmed: false,
  // 0.22：按日期筛选（today / tomorrow / after / week / nextweek / overdue / later / d:YYYY-MM-DD），null 是全部
  dayFilter: null,
  // 0.24：「今天」页上点了哪个数（must / follow / wait / done），null 是全部
  todayGroup: null,
};
const $ = (id) => document.getElementById(id);
const listEl = $('list');
const sideEl = $('side');
const headEl = $('head');
const quick = $('quick');
const previewEl = $('preview');

function hasKey() {
  const s = state.settings;
  return s && Object.values(s.providers).some((p) => p.api_key && p.api_key.trim());
}
const catIndex = (c) => state.settings.categories.indexOf(c);

// 底部提示气泡。opt.action = { label, fn } 时多一个按钮（比如「撤销」），opt.icon 换图标
// 鼠标停在气泡上时不自动消失（来得及点「撤销」）；消失时淡出，不是一下子没了
let toastTimer;
let toastAction = null;
let toastMs = 0;
function toast(text, err = false, opt = {}) {
  const t = $('toast');
  t.className = 'toast' + (err ? ' err' : '') + (opt.icon ? ' ' + opt.icon : '');
  t.innerHTML = icon(err ? 'bell' : opt.icon || 'check') + `<span>${esc(text)}</span>` +
    (opt.action ? `<button class="toast-btn">${esc(opt.action.label)}</button>` : '');
  toastAction = opt.action || null;
  toastMs = err ? 4000 : opt.action ? 5000 : 2600;
  armToast();
}
function armToast() {
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    const t = $('toast');
    if (t.matches(':hover')) return armToast();
    hideToast();
  }, toastMs);
}
function hideToast() {
  const t = $('toast');
  clearTimeout(toastTimer);
  toastAction = null;
  if (t.classList.contains('hidden') || t.classList.contains('leaving')) return;
  if (reduceMotion()) return t.classList.add('hidden');
  t.classList.add('leaving');
  setTimeout(() => { if (t.classList.contains('leaving')) t.className = 'toast hidden'; }, 160);
}
$('toast').addEventListener('click', async (e) => {
  if (!e.target.closest('.toast-btn') || !toastAction) return;
  const a = toastAction;
  toastAction = null;
  $('toast').classList.add('hidden');
  try { await a.fn(); } catch (err) { toast(String(err), true); }
});

// ---------- 记录热力图 ----------
const HEAT_WEEKS = 53;
// 热力图从哪天开始：往前数 52 周的那个周一
function heatStart() {
  const n = new Date();
  return ymd(new Date(n.getFullYear(), n.getMonth(), n.getDate() - ((n.getDay() + 6) % 7) - 7 * (HEAT_WEEKS - 1)));
}
// 取最近 W 周，按列（每列一周，周一到周日）排好；这周还没到的日子是 null
function heatWeeks(days, W) {
  const t = (new Date().getDay() + 6) % 7;
  const n = (W - 1) * 7 + t + 1;
  const list = days.slice(-n);
  while (list.length < n) list.unshift(null);
  for (let i = t + 1; i < 7; i++) list.push(undefined);
  return list;
}
const heatLevel = (n) => (n <= 0 ? 0 : n === 1 ? 1 : n <= 3 ? 2 : n <= 6 ? 3 : 4);
function heatCells(list, mode) {
  const today = ymd(new Date());
  return list.map((d) => {
    if (d === undefined) return '<i class="hc f"></i>';
    if (d === null) return '<i class="hc"></i>';
    const v = mode === 'done' ? d.done : d.created;
    return `<i class="hc l${heatLevel(v)}${d.date === today ? ' today' : ''}" data-d="${d.date}" data-c="${d.created}" data-n="${d.done}"></i>`;
  }).join('');
}
function heatTipText(el) {
  const d = parseDt(el.dataset.d + ' 00:00:00');
  const c = Number(el.dataset.c);
  const n = Number(el.dataset.n);
  const day = `${d.getMonth() + 1}月${d.getDate()}日 ${WD[d.getDay()]}`;
  if (!c && !n) return `${day} · 没有记录`;
  return `${day} · 记了 ${c} 条${n ? `，完成 ${n} 件` : ''}`;
}
// 鼠标移到格子上显示这天的数字
const tip = document.createElement('div');
tip.className = 'tip hidden';
document.body.appendChild(tip);
document.addEventListener('mouseover', (e) => {
  const el = e.target.closest && e.target.closest('.hc[data-d]');
  if (!el) { tip.classList.add('hidden'); return; }
  tip.textContent = heatTipText(el);
  tip.classList.remove('hidden');
  const r = el.getBoundingClientRect();
  const w = tip.offsetWidth;
  const x = Math.max(6, Math.min(window.innerWidth - w - 6, r.left + r.width / 2 - w / 2));
  const y = r.top - tip.offsetHeight - 6;
  tip.style.left = x + 'px';
  tip.style.top = (y < 4 ? r.bottom + 6 : y) + 'px';
});

// 这个月的日历格：一行一周（周一到周日），记得越多颜色越深；还没到的日子淡淡的
function monthCells(days) {
  const n = new Date();
  const today = ymd(n);
  const first = new Date(n.getFullYear(), n.getMonth(), 1);
  const dim = new Date(n.getFullYear(), n.getMonth() + 1, 0).getDate();
  const by = new Map(days.map((d) => [d.date, d]));
  let h = '<i class="mc blank"></i>'.repeat((first.getDay() + 6) % 7);
  let active = 0;
  for (let i = 1; i <= dim; i++) {
    const key = ymd(new Date(n.getFullYear(), n.getMonth(), i));
    const d = by.get(key) || { date: key, created: 0, done: 0 };
    if (key > today) { h += `<i class="mc f">${i}</i>`; continue; }
    if (d.created) active++;
    h += `<i class="mc hc l${heatLevel(d.created)}${key === today ? ' today' : ''}" data-d="${key}" data-c="${d.created}" data-n="${d.done}">${i}</i>`;
  }
  return { html: h, active };
}

// 左边栏底部的小卡片：连续天数 + 这个月的日历格，点开是「回顾」。今天还没记时多一行提醒
function streakCard(s) {
  if (!s) return '';
  const head = s.streak ? `连续记录 <b>${s.streak}</b> 天` : '还没有连续记录';
  const nudge = s.recorded_today ? '' : `<div class="ft">${s.streak ? '今天还没记，记一条保持连续' : '今天记一条，开始连续记录'}</div>`;
  const m = monthCells(s.days);
  return `<div class="streak-card ${state.view === 'review' && !state.query ? 'active' : ''}" data-view="review" title="本周记了 ${s.week_created} 条 · 点开看回顾">
    <div class="st">${icon('flame', 'flame' + (s.recorded_today ? ' hot' : ''))}<span class="grow">${head}</span><span class="mon">${new Date().getMonth() + 1}月 · ${m.active} 天</span>${icon('chevronRight', 'go')}</div>
    <div class="month-heat">${m.html}</div>${nudge}
  </div>`;
}

// ---------- 侧边栏 ----------
async function renderSide() {
  const [c, s] = await Promise.all([invoke('counts'), invoke('stats', { start: heatStart() })]);
  state.counts = c;
  state.stats = s;
  const num = { today: c.today, next7: c.next7, upcoming: c.upcoming + c.later, plan: c.plan_total ? `${c.plan_done} / ${c.plan_total}` : 0 };
  const isActive = (k) => (state.view === k && !state.category && !state.query ? 'active' : '');
  let h = `<div class="brand"><div class="logo">${icon('check')}</div><span>随手记</span></div>`;
  for (const [k, label, ic] of VIEWS) {
    const n = num[k];
    let badge = '';
    if (k === 'today' && c.overdue) badge = `<span class="count red" title="${c.overdue} 件已过期">${n}</span>`;
    else if (n) badge = `<span class="count">${n}</span>`;
    h += `<div class="nav ${isActive(k)}" data-view="${k}">${icon(ic)}<span class="label">${label}</span>${badge}</div>`;
  }
  h += `<div class="group"><span>分类</span><button class="icon-btn xs" data-cat-act="add" title="新建分类">${icon('plus')}</button></div>`;
  state.settings.categories.forEach((cat, i) => {
    const n = c.categories[cat] || 0;
    if (state.catEdit === cat) {
      h += `<div class="nav editing"><i class="dot" style="--c:${catColor(i)}"></i><input class="cat-input" data-old="${esc(cat)}" value="${esc(cat)}" maxlength="12" /></div>`;
    } else if (state.catConfirmDel === cat) {
      h += `<div class="nav confirm"><span class="label">删除分类「${esc(cat)}」？${n ? `其中 ${n} 条待办会变成未分类。` : ''}</span>
        <button class="mini danger" data-cat-act="del-yes" data-cat="${esc(cat)}">删除</button><button class="mini" data-cat-act="del-no">取消</button></div>`;
    } else {
      h += `<div class="nav cat ${state.category === cat && !state.query ? 'active' : ''}" data-cat="${esc(cat)}">
        <i class="dot" style="--c:${catColor(i)}"></i><span class="label">${esc(cat)}</span>${n ? `<span class="count">${n}</span>` : ''}
        <span class="cat-tools"><button class="icon-btn xs" data-cat-act="rename" data-cat="${esc(cat)}" title="改名">${icon('edit')}</button><button class="icon-btn xs danger" data-cat-act="del" data-cat="${esc(cat)}" title="删除">${icon('trash')}</button></span></div>`;
    }
  });
  if (state.catAdding) {
    h += `<div class="nav editing"><i class="dot" style="--c:${catColor(state.settings.categories.length)}"></i><input class="cat-input" data-old="" placeholder="新分类，回车保存" maxlength="12" /></div>`;
  }
  h += '<div class="spacer"></div>';
  h += streakCard(state.stats);
  h += `<div class="nav ${isActive('settings')}" data-view="settings">${icon('settings')}<span class="label">设置</span></div>`;
  // 选中的那一项换了：底下的白色块从原来的位置滑过来，而不是一下子跳过去
  const prev = sideEl.querySelector('.nav.active');
  const prevTop = prev ? prev.offsetTop : null;
  sideEl.innerHTML = h;
  const cur = sideEl.querySelector('.nav.active');
  if (cur && prevTop !== null && cur.offsetTop !== prevTop && !reduceMotion()) {
    cur.style.setProperty('--slide', `${prevTop - cur.offsetTop}px`);
    cur.classList.add('slide');
  }
  const ci = sideEl.querySelector('.cat-input');
  if (ci) { ci.focus(); ci.select(); }
}

// 0.26.0 起左栏没有「等回复」「收件箱」「待安排」了：老的入口（托盘、简报弹窗）带过来的换成现在的页面
const OLD_VIEWS = { waiting: 'today', inbox: 'today', later: 'upcoming' };
function go(view, category = '') {
  view = OLD_VIEWS[view] || view;
  state.view = view;
  state.category = category;
  state.query = '';
  state.editing = null;
  state.titleEdit = null;
  state.planNew = state.planEdit = state.planRemind = null;
  clearMulti(false);
  state.clearArmed = false;
  state.dayFilter = null;
  state.todayGroup = null;
  state.evForm = null;
  if (view === 'plan') state.planWeek = null;
  $('search').value = '';
  draft = null;
  draftProvider = null;
  $('scroll').scrollTop = 0;
  return refresh().then(enterView);
}

// 换了页面：标题和内容轻轻浮上来（很短，不让人等）
function enterView() {
  if (reduceMotion()) return;
  const opt = { duration: 220, easing: 'cubic-bezier(.16, 1, .3, 1)' };
  $('head').animate([{ opacity: 0, transform: 'translateY(4px)' }, { opacity: 1, transform: 'none' }], opt);
  listEl.animate([{ opacity: 0, transform: 'translateY(8px)' }, { opacity: 1, transform: 'none' }], { ...opt, duration: 280 });
}

sideEl.addEventListener('click', async (e) => {
  const a = e.target.closest('[data-cat-act]');
  if (a) return catAction(a.dataset.catAct, a.dataset.cat);
  const n = e.target.closest('[data-view], .nav[data-cat]');
  if (!n) return;
  if (n.dataset.cat !== undefined) go('all', n.dataset.cat);
  else go(n.dataset.view);
});

async function catAction(act, cat) {
  if (act === 'add') { state.catAdding = true; state.catEdit = null; return renderSide(); }
  if (act === 'rename') { state.catEdit = cat; state.catAdding = false; return renderSide(); }
  if (act === 'del') { state.catConfirmDel = cat; return renderSide(); }
  if (act === 'del-no') { state.catConfirmDel = null; return renderSide(); }
  if (act === 'del-yes') {
    state.catConfirmDel = null;
    try {
      state.settings.categories = await invoke('delete_category', { name: cat });
      if (state.category === cat) return go('all');
      toast(`已删除分类「${cat}」`);
    } catch (err) { toast(String(err), true); }
    return refresh();
  }
}

// 分类输入框：回车保存，Esc 取消，点别处也保存
async function commitCat(input, cancel) {
  if (input.dataset.done) return;
  input.dataset.done = '1';
  const old = input.dataset.old;
  const name = input.value.trim();
  state.catEdit = null;
  state.catAdding = false;
  if (!cancel && name && name !== old) {
    try {
      state.settings.categories = old
        ? await invoke('rename_category', { old, new: name })
        : await invoke('add_category', { name });
      if (old && state.category === old) state.category = name;
    } catch (err) { toast(String(err), true); }
  }
  await refresh();
}
sideEl.addEventListener('keydown', (e) => {
  if (!e.target.classList.contains('cat-input')) return;
  if (e.key === 'Escape') commitCat(e.target, true);
  else if (e.key === 'Enter' && !e.isComposing && e.keyCode !== 229) commitCat(e.target, false);
});
sideEl.addEventListener('focusout', (e) => {
  if (e.target.classList.contains('cat-input')) commitCat(e.target, false);
});

// ---------- 标题 ----------
function renderHead() {
  let title;
  let sub = '';
  let extra = '';
  if (state.query) { title = `搜索「${esc(state.query)}」`; }
  else if (state.category) { title = `<i class="dot" style="--c:${catColor(catIndex(state.category))}"></i>${esc(state.category)}`; sub = '这个分类下没完成的待办，在下面记的会直接归到这里'; }
  else if (state.view === 'settings') { title = '设置'; }
  else if (state.view === 'calendar') { title = '日历'; }
  else if (state.view === 'review') { title = '回顾'; sub = '每天随手记一点，事情就不会漏'; extra = `<div class="spacer"></div><button class="btn sm" data-act="open-report" data-kind="week">${icon('note')}写周报</button>`; }
  else if (state.view === 'report') ({ title, sub, extra } = reportHead());
  else if (state.view === 'plan') {
    const wk = state.planData && (state.planWeek ? state.planData.week === state.planWeek : state.planData.current) ? state.planData : null;
    title = planTitle(wk);
    ({ sub, extra } = planHeadExtra(wk));
  }
  else { title = VIEW_NAMES[state.view]; sub = SUBTITLE[state.view] ? SUBTITLE[state.view]() : ''; }
  if (state.view === 'calendar' && !state.query) {
    const m = state.calMonth || new Date();
    sub = `${m.getFullYear()} 年 ${m.getMonth() + 1} 月`;
    extra = `<div class="spacer"></div><div class="cal-head">
      <button class="btn sm" data-act="ev-new" title="在日历上标一件事或一个节日，比如去旅游（可以跨好几天）、生日">${icon('plus')}加事件</button>
      <button class="btn sm" data-act="cal-today">今天</button>
      <button class="icon-btn" data-act="cal-prev" title="上个月">${icon('chevronLeft')}</button>
      <button class="icon-btn" data-act="cal-next" title="下个月">${icon('chevronRight')}</button></div>`;
  }
  const todayHead = state.view === 'today' && !state.query && !state.category;
  if (todayHead) extra = `<button class="btn sm" data-act="open-report" data-kind="day" title="按今天完成的、跟进的、在等的、明天要做的，写一份日报">${icon('note')}写日报</button>`;
  if (canMulti()) extra = todayHead ? headTools() + extra : extra + headTools();
  else if (todayHead) extra = '<div class="spacer"></div>' + extra;
  headEl.innerHTML = `<h1>${title}</h1>${sub ? `<span class="sub">${sub}</span>` : ''}${extra}`;
  $('composer').classList.toggle('hidden', ['settings', 'done', 'review', 'plan', 'report'].includes(state.view) && !state.query);
  setPlaceholder();
}

// ---------- 列表 ----------
function actBtn(act, ic, title, cls = '') {
  return `<button class="icon-btn sm ${cls}" data-act="${act}" title="${title}">${icon(ic)}</button>`;
}

// 画到列表上的待办，右键菜单要用
const ITEM_CACHE = new Map();
function row(it, timeOnly = false) {
  ITEM_CACHE.set(it.id, it);
  const od = isOverdue(it);
  const review = it.needs_review && !it.done;
  const cls = ['item', od ? 'overdue' : '', review ? 'review' : '', it.done ? 'done' : '', state.flashId === it.id ? 'flash' : '',
    state.flipId === it.id ? 'flip-in' : '', state.sel === it.id ? 'sel' : '', state.multi.has(it.id) ? 'multi' : '', prioTint(it)].join(' ');
  let meta = '';
  if (it.done) {
    meta += `<span class="when">${icon('checkCircle')}完成于 ${esc(fmtDone(it.done_at))}</span>`;
  } else if (it.kind === 'none' || !it.due_at) {
    meta += `<button class="when" data-act="edit" title="设置时间">${icon('inbox')}没有时间，点这里设置</button>`;
  } else {
    const when = timeOnly ? fmtTime(it) : fmtWhen(it);
    meta += `<button class="when ${od ? 'red' : review ? 'warn' : ''}" data-act="edit" title="修改时间">${icon('clock')}${esc(when)}${od ? ' · ' + overdueText(it) : ''}</button>`;
    if (review) meta += '<span class="warn-note">请确认时间</span>';
  }
  meta += followChips(it);
  if (it.repeat && !it.done) meta += `<span class="rep" title="完成后自动排下一次">${icon('repeat')}${esc(repeatLabel(it.repeat))}</span>`;
  if (it.category) meta += `<span class="cat"><i class="dot" style="--c:${catColor(catIndex(it.category))}"></i>${esc(it.category)}</span>`;
  if (it.ai_status === 'pending') meta += `<span class="ai">${icon('sparkle')}AI 整理中</span>`;
  else if (it.ai_status === 'failed') meta += '<span class="ai err">AI 整理失败，稍后自动重试</span>';
  meta += detailChips(it);
  const title = state.titleEdit === it.id
    ? `<input class="title-input" value="${esc(it.title)}" maxlength="200" />`
    : `${prioBadge(it)}<span class="title" data-act="title" title="点击或双击这一行修改标题">${esc(it.title)}</span>${it.pinned && !it.done ? `<span class="pin-mark" title="已置顶">${icon('pin')}</span>` : ''}${!it.done && isFocusItem(it.id) ? `<span class="focus-mark" title="今日聚焦：先做这件">${icon('target')}</span>` : ''}`;
  const del = state.confirmDel === it.id
    ? '<button class="mini danger" data-act="del">确认删除</button>'
    : actBtn('del', 'trash', '删除', 'danger');
  const acts = it.done
    ? actBtn('d-open', 'note', '备注、子任务、附件') + actBtn('reopen', 'undo', '恢复成没完成') + del
    : actBtn('pin', 'pin', it.pinned ? '取消置顶' : '置顶', it.pinned ? 'on' : '') +
      actBtn('fu-follow', 'reply', '已跟进：记一句，选下次什么时候再看，可以标「等客户」「等内部」（F）') +
      actBtn('tomorrow', 'arrowRight', '推到明天') + actBtn('d-open', 'note', '备注、子任务、附件') + actBtn('edit', 'edit', '改时间和分类') + del;
  let h = `<div class="${cls}" data-id="${it.id}">
    <button class="check" data-act="${it.done ? 'reopen' : 'done'}" title="${it.done ? '恢复' : '完成'}">${icon('check')}</button>
    <div class="body"><div>${title}</div><div class="meta">${meta}</div>`;
  if (it.found && it.found.length) h += `<div class="found">${it.found.map((f) => `<span>${esc(f)}</span>`).join('')}</div>`;
  if (state.detailId === it.id) h += detailPanel(it);
  if (state.editing === it.id) h += editForm(it);
  if (state.followId === it.id && !it.done) h += followPanel(it);
  return h + `</div><div class="acts ${state.confirmDel === it.id ? 'show' : ''}">${acts}</div></div>`;
}

// 已经按天分组时只显示几点
function fmtTime(it) {
  const d = parseDt(it.due_at);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}${it.kind === 'deadline' ? ' 前' : ''}`;
}

function fmtDone(s) {
  if (!s) return '';
  const d = parseDt(s);
  return `${dayLabel(d)} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function quickTimes() {
  const n = new Date();
  const at = (days, h) => { const d = new Date(n.getFullYear(), n.getMonth(), n.getDate() + days, h, 0); return toInputDt(`${ymd(d)} ${pad(h)}:00`); };
  const monday = (8 - n.getDay()) % 7 || 7;
  const list = [];
  if (n.getHours() < 17) list.push(['今天 17:00', at(0, 17)]);
  list.push(['明天 9:00', at(1, 9)], ['后天 9:00', at(2, 9)], ['下周一 9:00', at(monday, 9)]);
  return list;
}

// 「重复」下拉框：每周、每月、每年按这一次的日期说清楚是哪天
function repeatOptions(due, cur) {
  const d = due ? parseDt(due.replace('T', ' ').slice(0, 16)) : null;
  const last = d && new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate() === d.getDate();
  const curKind = !cur ? '' : cur === 'monthly:last' ? 'monthly-last' : cur.split(':')[0];
  const opts = [['', '不重复'], ['daily', '每天'], ['weekdays', '每个工作日（周一到周五）']];
  if (d) {
    opts.push(['weekly', `每周${WD_CN[d.getDay() || 7]}`], ['monthly', `每月 ${d.getDate()} 号`]);
    if (last || curKind === 'monthly-last') opts.push(['monthly-last', '每月最后一天']);
    opts.push(['yearly', `每年 ${d.getMonth() + 1} 月 ${d.getDate()} 日`]);
  }
  return opts.map(([v, l]) => `<option value="${v}" ${v === curKind ? 'selected' : ''}>${l}</option>`).join('');
}

function editForm(it) {
  const cats = ['', ...state.settings.categories];
  const kind = it.kind === 'none' ? 'remind' : it.kind;
  return `<div class="edit">
    <label>时间</label>
    <div><input name="due" type="datetime-local" value="${toInputDt(it.due_at)}" />
      <div class="quick-times" style="margin-top:8px">${quickTimes().map(([l, v]) => `<button class="mini" data-act="qt" data-v="${v}">${l}</button>`).join('')}<button class="mini" data-act="qt" data-v="">不定时间</button></div></div>
    <label>方式</label>
    <select name="kind">
      <option value="remind" ${kind === 'remind' ? 'selected' : ''}>到点提醒</option>
      <option value="deadline" ${kind === 'deadline' ? 'selected' : ''}>截止时间（提前一天提醒）</option>
    </select>
    <label>重复</label>
    <div><select name="repeat">${repeatOptions(it.due_at, it.repeat)}</select><div class="help small">完成一次后，自动排好下一次</div></div>
    <label>分类</label>
    <select name="category">${cats.map((c) => `<option value="${esc(c)}" ${c === it.category ? 'selected' : ''}>${c ? esc(c) : '未分类'}</option>`).join('')}</select>
    <div class="btns"><button class="btn sm primary" data-act="save">保存</button><button class="btn sm ghost" data-act="cancel">取消</button></div>
  </div>`;
}

const box = (items, timeOnly = false) => `<div class="box">${items.map((it) => row(it, timeOnly)).join('')}</div>`;
const sec = (label, n, cls = '', f = '') => f
  ? `<div class="sec ${cls} pick ${state.dayFilter === f ? 'on' : ''}" data-act="dayf" data-f="${f}" title="${state.dayFilter === f ? '点一下显示全部' : '只看这一组'}"><span>${esc(label)}</span><span class="n">${n}</span></div>`
  : `<div class="sec ${cls}"><span>${esc(label)}</span><span class="n">${n}</span></div>`;

// ---------- 按日期筛选 ----------
const DAY_CHIPS = [['overdue', '已过期'], ['today', '今天'], ['tomorrow', '明天'], ['after', '后天'], ['week', '本周'], ['nextweek', '下周'], ['later', '待安排']];
function dayOff(n) { const t = new Date(); return ymd(new Date(t.getFullYear(), t.getMonth(), t.getDate() + n)); }
function dayMatch(it, f) {
  const d = it.kind !== 'none' && it.due_at ? it.due_at.slice(0, 10) : null;
  if (f === 'later') return !d;
  if (!d) return false;
  const wd = (new Date().getDay() + 6) % 7; // 周一是 0
  switch (f) {
    case 'overdue': return d < dayOff(0);
    case 'today': return d === dayOff(0);
    case 'tomorrow': return d === dayOff(1);
    case 'after': return d === dayOff(2);
    case 'week': return d >= dayOff(0) && d <= dayOff(6 - wd);
    case 'nextweek': return d >= dayOff(7 - wd) && d <= dayOff(13 - wd);
    default: return f.startsWith('d:') && d === f.slice(2);
  }
}
// 筛的是某一天：在上面记的没写时间的，就排到这一天
function dayFilterDate() {
  const f = state.dayFilter;
  if (!f || !canDayFilter()) return null;
  return { today: dayOff(0), tomorrow: dayOff(1), after: dayOff(2) }[f] || (f.startsWith('d:') ? f.slice(2) : null);
}
function canDayFilter() {
  return !state.query && ['upcoming', 'all', 'next7'].includes(state.view);
}
function dayFilterBar(items) {
  const chips = state.view === 'next7' ? DAY_CHIPS.filter(([k]) => ['overdue', 'today', 'tomorrow', 'after'].includes(k)) : DAY_CHIPS;
  const f = state.dayFilter;
  let h = `<button class="dchip ${f ? '' : 'on'}" data-act="dayf" data-f="">全部<span class="n">${items.length}</span></button>`;
  for (const [k, label] of chips) {
    const n = items.filter((it) => dayMatch(it, k)).length;
    if (!n && f !== k) continue;
    h += `<button class="dchip ${f === k ? 'on' : ''}" data-act="dayf" data-f="${k}">${label}<span class="n">${n}</span></button>`;
  }
  if (f && f.startsWith('d:')) {
    const n = items.filter((it) => dayMatch(it, f)).length;
    h += `<button class="dchip on" data-act="dayf" data-f="" title="显示全部">${esc(dayTitle(parseDt(f.slice(2) + ' 00:00:00')))}<span class="n">${n}</span>${icon('x')}</button>`;
  }
  return `<div class="dayf">${h}</div>`;
}
function dayEmpty() {
  return `<div class="empty small">${icon('calendar')}<div class="t1">这一天没有待办</div><div><a data-act="dayf" data-f="">显示全部</a></div></div>`;
}

// 按日期分组：已过期 → 各天 → 待安排
function byDay(items) {
  const today = new Date();
  const groups = new Map();
  const rank = (it) => {
    if (it.kind === 'none' || !it.due_at) return ['9999', '待安排', '', 'later'];
    const d = parseDt(it.due_at);
    if (isOverdue(it) && ymd(d) !== ymd(today)) return ['0000', '已过期', 'red', 'overdue'];
    return [ymd(d), dayTitle(d), '', 'd:' + ymd(d)];
  };
  const sorted = items.slice().sort((a, b) => (a.due_at || '9999').localeCompare(b.due_at || '9999'));
  for (const it of sorted) {
    const [key, label, cls, f] = rank(it);
    if (!groups.has(key)) groups.set(key, { label, cls, f, items: [] });
    groups.get(key).items.push(it);
  }
  return [...groups.entries()].sort((a, b) => a[0].localeCompare(b[0]))
    .map(([key, g]) => sec(g.label, g.items.length, g.cls, g.f) + box(g.items, key !== '0000' && key !== '9999')).join('');
}

// 未来 7 天：已过期的放最上面，然后今天起每天一组；没事的日子也列出来，一眼看出哪天空
function next7Groups(items) {
  const n = new Date();
  const today = ymd(n);
  let h = '';
  const overdue = items.filter((i) => i.due_at.slice(0, 10) < today);
  if (overdue.length) h += sec('已过期', overdue.length, 'red', 'overdue') + box(overdue);
  for (let i = 0; i < 7; i++) {
    const d = new Date(n.getFullYear(), n.getMonth(), n.getDate() + i);
    const key = ymd(d);
    const list = items.filter((it) => it.due_at.slice(0, 10) === key);
    if (state.dayFilter && !list.length) continue;
    const info = typeof dayInfo === 'function' ? dayInfo(d) : {};
    const tag = info.off ? ` · ${info.off}放假` : info.work ? ` · ${info.work}调休上班` : info.fest ? ` · ${info.festName}` : '';
    const wkend = (d.getDay() === 0 || d.getDay() === 6) && !info.work;
    const over = state.adv && state.adv.overloads.some((o) => o.day === key) ? ' · 排得有点满' : '';
    h += `<div class="day7 ${list.length ? '' : 'empty7'} ${info.off || (wkend && !info.work) ? 'rest' : ''} ${over ? 'over7' : ''}" data-date="${key}">` + evSec(sec(dayTitle(d) + tag + over, list.length || '', '', 'd:' + key), key) +
      (list.length ? box(list, true) : `<div class="none7">没有安排${i ? '' : '，今天可以轻松点'}</div>`) + '</div>';
  }
  return h;
}

let holidaysLoaded = false;
async function ensureHolidays() {
  if (holidaysLoaded) return;
  holidaysLoaded = true;
  await loadHolidays();
}

// 今天的事都做完了：打个勾，刚做完最后一件时撒点彩纸
function cheerState() {
  const c = state.counts;
  const s = state.stats;
  let confetti = '';
  if (state.justCleared) {
    state.justCleared = false;
    confetti = '<div class="confetti">' + Array.from({ length: 26 }, (_, i) => {
      const a = (i / 26) * Math.PI * 2 + Math.random() * 0.4;
      const r = 70 + Math.random() * 70;
      return `<i style="--x:${(Math.cos(a) * r).toFixed(0)}px;--y:${(Math.sin(a) * r - 30).toFixed(0)}px;--r:${(Math.random() * 540 - 270).toFixed(0)}deg;--c:${CAT_COLORS[i % 8]};--d:${(0.7 + Math.random() * 0.5).toFixed(2)}s"></i>`;
    }).join('') + '</div>';
  }
  const streak = s && s.recorded_today && s.streak > 1 ? ` · 连续记录 ${s.streak} 天` : '';
  return `<div class="empty cheer"><div class="cheer-mark">${confetti}${icon('check')}</div>
    <div class="t1">今天的事都做完了</div><div>今天完成了 ${c.done_today} 件${streak}</div></div>`;
}

function emptyState() {
  if (state.view === 'today' && !state.query && !state.category && state.counts && state.counts.done_today > 0) return cheerState();
  if (state.category && !state.query) return `<div class="empty">${icon('layers')}<div class="t1">「${esc(state.category)}」下还没有待办</div><div>在上面记一条，会直接归到这个分类</div></div>`;
  const e = {
    today: ['sun', '今天没有要做的事', '在上面记一条，或在任何地方按快捷键随手记'],
    upcoming: ['upcoming', '明天以后还没有安排', '记的时候说上时间，比如「下周三给 GB-LC 报价」；没写时间的也放在这里'],
    later: ['inbox', '待安排是空的', '没写时间的待办会放在这里'],
    done: ['checkCircle', '还没有完成的事', ''],
  }[state.query || state.category ? 'x' : state.view] || [state.query ? 'search' : 'layers', state.query ? '没有找到' : '这里是空的', state.query ? '换个关键词试试，比如单号的一部分' : ''];
  return `<div class="empty">${icon(e[0])}<div class="t1">${e[1]}</div><div>${e[2]}</div></div>`;
}

function banners() {
  let h = '';
  if (state.updateMsg) h += `<div class="banner info">${icon('refresh')}<div class="grow">${esc(state.updateMsg)}</div></div>`;
  else if (state.update) {
    h += state.updating
      ? `<div class="banner info">${icon('refresh')}<div class="grow">正在下载新版本，装好后会自动重新打开…</div></div>`
      : `<div class="banner info">${icon('refresh')}<div class="grow">有新版本 ${esc(state.update.version)}。<a data-act="install-update">现在更新</a>${state.update.notes ? `<div class="notes">${esc(state.update.notes)}</div>` : ''}</div></div>`;
  }
  if (state.hotkeyError) h += `<div class="banner">${icon('bell')}<div class="grow">${esc(state.hotkeyError)} <a data-act="go-settings">去设置</a></div></div>`;
  if (!hasKey() && state.view === 'today' && !state.query && localStorage.getItem('ai-tip-off') !== '1') {
    h += `<div class="banner">${icon('sparkle')}<div class="grow">还没设置 AI：现在按本地规则识别时间、去掉标题里的时间话。<a data-act="go-settings">去设置 AI</a></div><button class="icon-btn xs" data-act="ai-tip-off" title="知道了，不再提示（设置里随时能填）">${icon('x')}</button></div>`;
  }
  return h;
}

// 每次重画加一；画到一半发现又有新的一次（比如刚切到别的页面），就不再往页面上写，免得把新页面盖掉
let renderSeq = 0;
async function renderList() {
  const tok = ++renderSeq;
  renderHead();
  if (state.view === 'settings') return renderSettings();
  if (state.view === 'calendar' && !state.query) return renderCalendar();
  if (state.view === 'review' && !state.query) return renderReview();
  if (state.view === 'plan' && !state.query) return renderPlan();
  if (state.view === 'report' && !state.query) return renderReport();
  if (state.query) return renderSearch();
  const view = state.view;
  const items = await invoke('list_items', { view, category: state.category || null, query: state.query || null });
  await loadDetail(items);
  if (tok !== renderSeq) return;
  let h = banners();
  const plain = !state.category;
  if (plain && ['today', 'next7', 'upcoming', 'later'].includes(view)) await loadAdvise();
  if (tok !== renderSeq) return;
  if (view === 'today' && plain) h += todayTiles(items) + (await focusCard()) + overloadCards() + (await briefCard());
  if (view === 'next7' && plain) h += overloadCards();
  if ((view === 'later' || view === 'upcoming') && plain) h += suggCard();
  if (tok !== renderSeq) return;
  if (view === 'next7' && !state.category) { await ensureHolidays(); await loadNext7Events(); }
  if (tok !== renderSeq) return;
  let shown = items;
  if (canDayFilter() && items.length) {
    h += dayFilterBar(items);
    if (state.dayFilter) shown = items.filter((it) => dayMatch(it, state.dayFilter));
  }
  if (view === 'today' && plain && state.todayGroup) h += await todayList(shown);
  else if (!items.length && view !== 'next7') h += emptyState();
  else if (!shown.length) h += dayEmpty();
  else if (view === 'today' && !state.category) h += await todayList(shown);
  else if (view === 'next7') h += next7Groups(shown);
  else if ((view === 'upcoming' || view === 'all') && !state.query) h += byDay(shown);
  else h += box(shown);
  listEl.innerHTML = h;
  afterRender();
}

// 刚打开的「改时间」「详情」面板：展开一下；之后列表刷新重画时不再重复播放
let openPanels = new Set();
function revealPanels() {
  const now = new Set();
  listEl.querySelectorAll('.item[data-id] .edit, .item[data-id] .detail, .item[data-id] .follow').forEach((p) => {
    const key = (p.classList.contains('edit') ? 'e' : p.classList.contains('follow') ? 'f' : 'd') + p.closest('.item').dataset.id;
    now.add(key);
    if (!openPanels.has(key)) p.classList.add('reveal');
  });
  openPanels = now;
}

function afterRender() {
  syncMulti();
  revealPanels();
  afterDetailRender();
  afterFollowRender();
  animateRings(listEl);
  const ti = listEl.querySelector('.title-input');
  if (ti) { ti.focus(); ti.setSelectionRange(ti.value.length, ti.value.length); }
  if (state.flashId) {
    const el = listEl.querySelector(`.item[data-id="${state.flashId}"]`);
    if (el) el.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }
}

// 后台说待办变了：等一小会儿再刷新。自己点的操作做完会马上刷新一次，这时就不用再画第二遍；
// 窗口藏在托盘里的时候先不画，等打开时再画。
let refreshTimer = null;
let refreshStale = false;
function refreshSoon() {
  if (document.hidden && !window.__qnSelftest) { refreshStale = true; return; }
  clearTimeout(refreshTimer);
  refreshTimer = setTimeout(refresh, 50);
}
function refreshIfStale() { if (refreshStale && !document.hidden) refreshSoon(); }
document.addEventListener('visibilitychange', refreshIfStale);
window.addEventListener('focus', refreshIfStale);

async function refresh() {
  clearTimeout(refreshTimer);
  refreshStale = false;
  if (state.catEdit === null && !state.catAdding) await renderSide();
  renderOnTop();
  // 正在改的时候不刷新，免得输入的内容被冲掉
  if (state.editing !== null || state.titleEdit !== null) return;
  // 「已跟进」面板里正在写一句的，也不刷新
  const fu = listEl.querySelector('.fu-input');
  if (state.followId !== null && fu && fu.value.trim()) return;
  if (state.logEdit !== null && listEl.querySelector('.log-edit')) return;
  if (detailBusy()) return;
  // 周计划正在写的一行、正在设的提醒，也不刷新
  const pin = listEl.querySelector('.plan-input');
  if (state.view === 'plan' && (state.planRemind !== null || (pin && pin.value.trim()))) return;
  if (state.view === 'settings' && listEl.querySelector('.settings')) return;
  // 日历上正在加 / 改事件
  if (state.view === 'calendar' && state.evForm) return;
  // 日报里改过的，不刷新
  if (state.view === 'report' && (state.report.edited !== null || state.report.busy)) return;
  await renderList();
}

// 列表上的各种按钮
document.querySelector('.page').addEventListener('click', async (e) => {
  const btn = e.target.closest('[data-act]');
  if (!btn || state.view === 'settings' && !btn.closest('.item')) return;
  const act = btn.dataset.act;
  if (act === 'go-settings') return go('settings');
  if (act === 'install-update') return installUpdate();
  if (act === 'ai-tip-off') { localStorage.setItem('ai-tip-off', '1'); return renderList(); }
  if (act === 'cal-prev' || act === 'cal-next') {
    const m = state.calMonth;
    state.calMonth = new Date(m.getFullYear(), m.getMonth() + (act === 'cal-prev' ? -1 : 1), 1);
    renderHead();
    await renderCalendar();
    return slideIn(listEl.querySelector('.cal'), act === 'cal-prev' ? -1 : 1);
  }
  if (act.startsWith('ev-')) return evAct(act, btn);
  if (act === 'cal-today') { state.calMonth = null; state.calSel = null; await renderCalendar(); return renderHead(); }
  if (act === 'cal-day' && state.evForm) return evPickDay(btn.dataset.date);
  if (act === 'cal-day') { state.calSel = btn.dataset.date; updatePreview(); return renderCalendar(); }
  if (act === 'heat-mode') { state.heatMode = btn.dataset.mode; return renderReview(); }
  if (act === 'dayf') {
    const f = btn.dataset.f || null;
    state.dayFilter = state.dayFilter === f ? null : f;
    clearMulti(false);
    updatePreview();
    setPlaceholder();
    await renderList();
    if (!reduceMotion()) listEl.querySelectorAll('.box, .sec:not(.pick.on)').forEach((el) => el.animate([{ opacity: 0, transform: 'translateY(4px)' }, { opacity: 1, transform: 'none' }], { duration: 200, easing: 'cubic-bezier(.16, 1, .3, 1)' }));
    return;
  }
  if (act === 'tgroup') {
    const g = btn.dataset.g || null;
    state.todayGroup = state.todayGroup === g ? null : g;
    clearMulti(false);
    await renderList();
    if (!reduceMotion()) listEl.querySelectorAll('.box, .sec, .empty').forEach((el) => el.animate([{ opacity: 0, transform: 'translateY(4px)' }, { opacity: 1, transform: 'none' }], { duration: 200, easing: 'cubic-bezier(.16, 1, .3, 1)' }));
    return;
  }
  if (act === 'top-done' || act === 'top-open') {
    try { await topAction(act, btn); } catch (err) { toast(String(err), true); renderList(); }
    return;
  }
  if (act.startsWith('ib-')) {
    try { await inboxAction(act, btn); } catch (err) { toast(String(err), true); }
    return;
  }
  if (act.startsWith('rp-')) {
    try { await reportAction(act, btn); } catch (err) { toast(String(err), true); }
    return;
  }
  if (act === 'open-report') return openReport(btn.dataset.kind || 'day');
  if (act === 'to-inbox') {
    const v = quick.value.trim();
    quick.value = '';
    previewEl.innerHTML = '';
    return openInbox(v, true);
  }
  if (act.startsWith('focus-')) {
    try { await focusAction(act, btn); } catch (err) { toast(String(err), true); renderList(); }
    return;
  }
  if (/^(ov|sg|wk)-/.test(act)) {
    try { await adviseAction(act, btn); } catch (err) { toast(String(err), true); renderList(); }
    return;
  }
  if (act.startsWith('rev-')) {
    try { await reviewAction(act, btn); } catch (err) { toast(String(err), true); renderReview(); }
    return;
  }
  if (act.startsWith('s-')) {
    try { await searchAction(act, btn); } catch (err) { toast(String(err), true); }
    return;
  }
  if (act.startsWith('brief-') || act.startsWith('nudge-')) {
    try { await assistAction(act, btn); } catch (err) { toast(String(err), true); }
    return;
  }
  if (act === 'plan-draft' || act.startsWith('draft-')) {
    try { await draftAction(act); } catch (err) { toast(String(err), true); }
    return;
  }
  if (act.startsWith('fu-')) {
    const itemEl = btn.closest('.item');
    const id = itemEl ? Number(itemEl.dataset.id) : state.detailId;
    try { await followAction(act, btn, id); } catch (err) { toast(String(err), true); renderList(); }
    return;
  }
  if (act.startsWith('d-')) {
    const itemEl = btn.closest('.item');
    try { await detailAction(act, btn, itemEl ? Number(itemEl.dataset.id) : state.detailId); } catch (err) { toast(String(err), true); }
    return;
  }
  if (act.startsWith('plan-')) {
    try { await planAction(act, btn); } catch (err) { toast(String(err), true); }
    return;
  }
  const itemEl = btn.closest('.item');
  if (!itemEl) return;
  const id = Number(itemEl.dataset.id);
  try {
    if (act === 'done') return completeItem(itemEl, id);
    else if (act === 'reopen') await invoke('reopen_item', { id });
    else if (act === 'tomorrow') { await invoke('snooze_item', { id, mode: 'tomorrow' }); toast('已推到明天'); }
    else if (act === 'pin') await invoke('toggle_pin', { id });
    else if (act === 'title') { state.titleEdit = id; state.editing = null; await renderList(); }
    else if (act === 'edit') { state.editing = state.editing === id ? null : id; state.titleEdit = null; await renderList(); }
    else if (act === 'cancel') { state.editing = null; await renderList(); }
    else if (act === 'qt') {
      itemEl.querySelector('[name=due]').value = btn.dataset.v;
      refreshRepeat(itemEl);
    } else if (act === 'del') {
      if (state.confirmDel === id) { state.confirmDel = null; undoableDelete(await invoke('delete_item', { id }), '已删除'); }
      else {
        state.confirmDel = id;
        await renderList();
        setTimeout(() => { if (state.confirmDel === id) { state.confirmDel = null; renderList(); } }, 4000);
      }
    } else if (act === 'save') {
      const f = itemEl.querySelector('.edit');
      const due = f.querySelector('[name=due]').value;
      const kind = due ? f.querySelector('[name=kind]').value : 'none';
      const title = itemEl.querySelector('.title').textContent;
      const repeat = repeatRule(f.querySelector('[name=repeat]').value, due);
      await invoke('update_item', { id, title, category: f.querySelector('[name=category]').value, kind, dueAt: due || null, repeat });
      state.editing = null;
      state.flashId = id;
      const it = { kind, due_at: due ? due.replace('T', ' ') + ':00' : null };
      toast(due ? `已改到 ${fmtWhen(it)}${repeat ? ' · ' + repeatLabel(repeat) + '重复' : ''}` : '已放进「待安排」');
      await refresh();
      setTimeout(() => { state.flashId = null; }, 2000);
    }
  } catch (err) {
    toast(String(err), true);
  }
});

// 改了时间：「重复」里的「每周几」「每月几号」跟着变
function refreshRepeat(itemEl) {
  const sel = itemEl.querySelector('[name=repeat]');
  const due = itemEl.querySelector('[name=due]');
  if (!sel || !due) return;
  const v = sel.value;
  sel.innerHTML = repeatOptions(due.value, repeatRule(v, due.value) || null);
  if (![...sel.options].some((o) => o.value === v)) sel.value = '';
  else sel.value = v;
}
listEl.addEventListener('input', (e) => {
  if (e.target.name === 'due') refreshRepeat(e.target.closest('.item'));
});

// 打勾：先播放完成的动画，再真正完成；提示里可以撤销
async function completeItem(itemEl, id) {
  if (itemEl.classList.contains('completing')) return;
  const last = state.view === 'today' && !state.category && !state.query && listEl.querySelectorAll('.item:not(.done)').length === 1;
  itemEl.classList.add('completing');
  await new Promise((r) => setTimeout(r, 380));
  await collapseRow(itemEl);
  // 完成后后台会通知刷新列表；彩纸标记要在那之前设好
  state.justCleared = last;
  let next = null;
  try {
    next = await invoke('complete_item', { id });
  } catch (err) {
    state.justCleared = false;
    itemEl.classList.remove('completing');
    return toast(String(err), true);
  }
  const c = await invoke('counts');
  // 重复的：已经排好下一次（在列表里的话翻出来）
  if (next) {
    state.justCleared = false;
    state.flipId = next.id;
    setTimeout(() => { if (state.flipId === next.id) state.flipId = null; }, 1500);
  }
  const focus = isFocusItem(id);
  const msg = focus ? '做完了今天最重要的一件' + (next ? ` · 下一次 ${fmtWhen(next)}` : '')
    : next ? `完成了 · 下一次 ${fmtWhen(next)}` : last ? '今天的事都做完了' : `完成了 · 今天第 ${c.done_today} 件`;
  toast(msg, false, {
    icon: focus ? 'award' : undefined,
    action: {
      label: '撤销',
      fn: async () => {
        state.justCleared = false;
        state.flashId = id;
        await invoke('reopen_item', { id });
        setTimeout(() => { if (state.flashId === id) state.flashId = null; }, 2000);
      },
    },
  });
}

// 点标题直接改：回车或点别处保存，Esc 取消
async function commitTitle(input, cancel) {
  if (input.dataset.done) return;
  input.dataset.done = '1';
  const id = state.titleEdit;
  state.titleEdit = null;
  const v = input.value.trim();
  const old = input.defaultValue.trim();
  if (!cancel && v && v !== old) {
    try { await invoke('rename_item', { id, title: v }); } catch (err) { toast(String(err), true); }
  }
  await refresh();
}
listEl.addEventListener('keydown', (e) => {
  if (!e.target.classList.contains('title-input')) return;
  if (e.key === 'Escape') { e.stopPropagation(); commitTitle(e.target, true); }
  else if (e.key === 'Enter' && !e.isComposing && e.keyCode !== 229) commitTitle(e.target, false);
});
listEl.addEventListener('focusout', (e) => {
  if (e.target.classList.contains('title-input')) commitTitle(e.target, false);
});
// 双击这一行任何空白处都能改标题（勾、按钮、输入框、展开的备注和改时间里面不算）
listEl.addEventListener('dblclick', async (e) => {
  if (state.selectMode) return;
  if (e.target.closest('button, input, textarea, select, a, label, .edit, .detail, .acts, .found, [contenteditable]')) return;
  const el = e.target.closest('.item[data-id]');
  if (!el || el.classList.contains('completing') || !el.closest('#list')) return;
  const id = Number(el.dataset.id);
  if (state.titleEdit === id) return;
  window.getSelection().removeAllRanges();
  state.titleEdit = id;
  state.editing = null;
  await renderList();
});

// ---------- 快速记录 ----------
let pvTimer;
async function updatePreview() {
  previewEl.classList.remove('err');
  const v = quick.value.trim();
  if (!v) { previewEl.innerHTML = ''; return; }
  const kind = await invoke('input_intent', { raw: v });
  const html = kind === 'new'
    ? previewText({ ...(await invoke('preview_item', { raw: v, onDate: state.view === 'calendar' ? state.calSel : dayFilterDate() })), ...(state.category && !state.query ? { category: null } : {}) }) +
      (state.category && !state.query ? `<span class="pv-cat"><i class="dot" style="--c:${catColor(catIndex(state.category))}"></i>归到「${esc(state.category)}」</span>` : '')
    : intentPreview(kind);
  // 一大段、好几件事：提示拆成多条
  const multi = kind === 'new' && v.length >= 40 && (await invoke('inbox_looks_multi', { text: v }));
  if (quick.value.trim() === v) previewEl.innerHTML = html + (multi ? `<button class="pv-multi" data-act="to-inbox" title="拆成一条条待办，确认一下再保存">${icon('sparkle')}像是好几件事 · 拆成多条</button>` : '');
}
quick.addEventListener('input', () => { clearTimeout(pvTimer); pvTimer = setTimeout(updatePreview, 120); });

// 一句话改待办、随口问：结果显示在输入框下面
const askBox = askPanel($('ask-box'), {
  onNew: (raw) => addNew(raw),
  onApplied: (changes, token) => {
    const undo = undoChanges(changes, token);
    const first = changes.find((c) => c.action !== 'delete' && c.action !== 'done');
    if (first) flash(first.item.id);
    toast(changedText(changes), false, undo ? { action: { label: '撤销', fn: async () => { await undo(); toast('已撤销'); } } } : {});
    quick.focus();
  },
  onReveal: (it) => revealItem(it),
});

// 话筒：说完转成文字填进输入框，看一眼再回车
const mic = voiceButton($('mic'), {
  onText: (text) => {
    quick.value = (quick.value.trim() ? quick.value.trim() + ' ' : '') + text;
    quick.focus();
    updatePreview();
  },
  onState: (st, text) => {
    $('composer').classList.toggle('listening', st === 'rec');
    if (st === 'idle') return updatePreview();
    previewEl.innerHTML = `${icon(st === 'err' ? 'bell' : 'mic')}<span>${esc(text)}</span>`;
    previewEl.classList.toggle('err', st === 'err');
  },
});

quick.addEventListener('keydown', async (e) => {
  // 正在录音：回车结束、Esc 取消
  if (mic.recording && (e.key === 'Enter' || e.key === 'Escape')) {
    e.preventDefault();
    e.stopPropagation();
    if (e.key === 'Enter') mic.finish();
    else mic.cancel();
    return;
  }
  if (e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
  if (mic.busy) return;
  const v = quick.value.trim();
  if (!v) {
    // 面板开着时直接回车：确认修改
    if (askBox.canApply()) askBox.apply();
    return;
  }
  quick.value = '';
  previewEl.innerHTML = '';
  const kind = await invoke('input_intent', { raw: v });
  if (kind !== 'new') return askBox.start(kind, v);
  askBox.close();
  addNew(v);
});

async function addNew(v) {
  nextExample();
  const before = state.stats;
  try {
    const it = await invoke('add_item', { raw: v, onDate: state.view === 'calendar' ? state.calSel : dayFilterDate(), category: state.category || null });
    await showNewItem(it, before);
  } catch (err) {
    // 等的时候又打了新的：把没记上的接在前面，两句都不丢
    quick.value = quick.value.trim() && quick.value !== v ? `${v} ${quick.value}` : v;
    toast(String(err), true);
  }
}

function flash(id) {
  state.flashId = id;
  setTimeout(() => { if (state.flashId === id) state.flashId = null; }, 2200);
}

// 点了回答里的某条：跳到它所在的视图并高亮
async function revealItem(it) {
  state.view = it.done ? 'done' : targetView(it);
  state.category = '';
  state.query = '';
  $('search').value = '';
  flash(it.id);
  await refresh();
}

// 记完以后跳到这条所在的视图，并高亮一下
async function showNewItem(it, before) {
  const tv = targetView(it);
  const from = $('composer').getBoundingClientRect();
  // 在某个分类下记的：留在这个分类里，不跳走
  const inCat = state.category && it.category === state.category && !state.query;
  if (!inCat) flyToNav(it.title, from, `.nav[data-view="${tv}"]`);
  state.flashId = it.id;
  if (inCat) {
    // 留在原地
  } else if (state.view === 'calendar' && it.due_at && it.kind !== 'none') {
    const d = parseDt(it.due_at);
    state.calSel = ymd(d);
    state.calMonth = new Date(d.getFullYear(), d.getMonth(), 1);
  } else if (!(state.view === 'all' && !state.category && !state.query)) {
    state.view = tv;
    state.category = '';
    state.query = '';
    $('search').value = '';
  }
  await refresh();
  const msg = `已记到「${inCat ? it.category : targetName(it)}」${it.kind !== 'none' && it.due_at ? ' · ' + fmtWhen(it) : ''}`;
  const cheer = recordCheer(before, state.stats);
  toast(cheer ? cheer.text : msg, false, cheer ? { icon: cheer.icon } : {});
  setTimeout(() => { if (state.flashId === it.id) state.flashId = null; }, 2200);
}

// 记到整数条、或今天第一条接上了连续记录时，提示一下
const TOTAL_MILESTONES = [10, 50, 100, 200, 300, 500, 1000, 2000, 5000];
function recordCheer(b, a) {
  if (!a) return null;
  if (TOTAL_MILESTONES.includes(a.total_created)) return { icon: 'award', text: `这是你记的第 ${a.total_created} 条，继续保持` };
  if (b && !b.recorded_today && a.recorded_today) {
    return a.streak >= 2
      ? { icon: 'flame', text: `今天第一条 · 已经连续记录 ${a.streak} 天` }
      : { icon: 'flame', text: '今天第一条 · 明天再记一条就是连续 2 天' };
  }
  return null;
}

// 输入框里的例句，每记一条换一个
const EXAMPLES = [
  '记一条，比如：下周三给 GB-LC 报价',
  '记一条，比如：明天上午 10 点跟进 IL-SLA',
  '记一条，比如：周五前 L-SLA-261126-FT 要发货',
  '记一条，比如：月底前整理服务器报价单',
  '记一条，比如：后天下午 3 点和客户开会',
  '也可以问：GB-LC 最近我都做了什么？',
  '也可以改：把 IL-SLA 的跟进改到周五',
];
let exampleIdx = 0;
function nextExample() {
  exampleIdx = (exampleIdx + 1) % EXAMPLES.length;
  setPlaceholder();
}
// 在某个分类下：提示记的会归到这个分类
function setPlaceholder() {
  const fd = dayFilterDate();
  if (fd) {
    quick.placeholder = `记到${dayTitle(parseDt(fd + ' 00:00:00')).split(' · ')[0]}${state.category ? `「${state.category}」` : ''}，没写日子的就排在这天`;
    return;
  }
  quick.placeholder = state.category && !state.query
    ? `记到「${state.category}」，比如：${EXAMPLES[exampleIdx % 5].replace(/^记一条，比如：/, '')}`
    : EXAMPLES[exampleIdx];
}

let searchTimer;
$('search').addEventListener('input', (e) => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    const q = e.target.value.trim();
    if (q !== state.query) { state.searchScope = 'all'; state.searchMore = false; }
    state.query = q;
    if (['settings', 'calendar', 'review', 'plan', 'report'].includes(state.view)) state.view = 'all';
    state.editing = null;
    state.titleEdit = null;
    refresh();
  }, 250);
});

// ---------- 键盘 ----------
// / 或 Ctrl+N（Mac 是 ⌘N）：开始记一条；Ctrl+F：搜索；在搜索框里按 Esc：清空
document.addEventListener('keydown', (e) => {
  const mod = e.ctrlKey || e.metaKey;
  const typing = e.target.closest && e.target.closest('input, textarea, select, [contenteditable]');
  const key = e.key.toLowerCase();
  if ((e.key === '/' && !typing && !mod) || (mod && key === 'n' && !e.shiftKey && !e.altKey)) {
    e.preventDefault();
    if ($('composer').classList.contains('hidden')) go('today').then(() => quick.focus());
    else quick.focus();
  } else if (mod && key === 'f' && !e.shiftKey && !e.altKey) {
    e.preventDefault();
    $('search').focus();
    $('search').select();
  } else if (e.key === 'Escape' && e.target.id === 'search') {
    if (e.target.value) {
      e.target.value = '';
      state.query = '';
      refresh();
    }
    e.target.blur();
  } else if (e.key === 'Escape' && e.target === quick) {
    quick.value = '';
    previewEl.innerHTML = '';
    askBox.close();
    quick.blur();
  } else if (e.key === 'Escape') {
    // Esc：收起展开的详情、改时间、确认删除，取消多选。备注里按 Esc 也收起（已经自动保存）
    const t = e.target;
    const inPanel = t.closest && t.closest('.detail, .edit, .follow');
    if (typing && !inPanel) return;
    if (collapseOpen()) { e.preventDefault(); if (inPanel) t.blur(); }
  } else if (mod && key === 'a' && !typing && canMulti()) {
    e.preventDefault();
    selectAll();
  } else if ((e.key === 'Delete' || e.key === 'Backspace') && !typing && state.multi.size) {
    e.preventDefault();
    e.stopImmediatePropagation();
    bulkAction('del');
  }
});

// ---------- 设置 ----------
// 语音转文字用哪家：当前的、备用的，再按 OpenAI、智谱、通义千问、Gemini 的顺序找填了 Key 的（和后台一致）
function voiceNote(st) {
  const names = { openai: 'OpenAI', glm: '智谱 GLM', qwen: '通义千问', gemini: 'Gemini' };
  const k = [st.provider, st.fallback, 'openai', 'glm', 'qwen', 'gemini']
    .find((x) => names[x] && st.providers[x] && st.providers[x].api_key.trim());
  return k
    ? `点输入框右边的${icon('mic')}说一句，转成文字填进输入框，看一眼再回车。现在用 <b>${names[k]}</b> 转文字。`
    : `点输入框右边的${icon('mic')}说一句就能记。要用 OpenAI、智谱、通义千问或 Gemini 的 Key（DeepSeek 不支持语音），在上面填一家就行；也可以用系统自带的听写：Windows 按 Win+H，Mac 按两下 Fn 键。`;
}

let draft = null;
let draftProvider = null;

// 设置分成几页，点上面的标签切换，不用一直往下滑
const SET_TABS = [
  ['ai', 'AI', 'sparkle'], ['todo', '待办和分类', 'layers'], ['assist', '提醒和助手', 'bell'], ['plan', '周计划', 'target'],
  ['look', '外观和快捷键', 'sun'], ['data', '备份和导出', 'database'], ['about', '关于', 'refresh'],
];
function showSetTab(tab) {
  state.setTab = tab;
  listEl.querySelectorAll('.settings section[data-tab]').forEach((sec) => { sec.hidden = sec.dataset.tab !== tab; });
  listEl.querySelectorAll('.set-tabs button').forEach((b) => b.classList.toggle('on', b.dataset.setTab === tab));
  // 备份、关于这两页点了就生效，不用「保存设置」
  const bar = listEl.querySelector('.save-bar');
  if (bar) bar.hidden = tab === 'data' || tab === 'about';
}

function renderSettings() {
  if (!draft) draft = JSON.parse(JSON.stringify(state.settings));
  if (!draftProvider) draftProvider = draft.provider;
  const p = draft.providers[draftProvider];
  const pname = PROVIDERS.find(([k]) => k === draftProvider)[1];
  const opts = (sel) => PROVIDERS.map(([k, n]) => `<option value="${k}" ${k === sel ? 'selected' : ''}>${n}</option>`).join('');
  const fetched = state.models[draftProvider] || [];
  const cats = state.settings.categories;
  const psecs = state.settings.plan_sections;
  const n = state.counts ? state.counts.categories : {};
  const tab = state.setTab || 'ai';
  listEl.innerHTML = `<div class="settings">
    <div class="set-tabs">${SET_TABS.map(([k, l, ic]) => `<button class="${k === tab ? 'on' : ''}" data-set-tab="${k}">${icon(ic)}${l}</button>`).join('')}</div>
    <section data-tab="ai">
      <h3>${icon('sparkle')}AI 整理</h3>
      <p class="desc">记下的话会交给 AI 整理成标题、分类和时间。每家的 API Key 分开保存，只存在这台电脑上。</p>
      <div class="row"><label>使用</label><select id="s-provider">${opts(draft.provider)}</select></div>
      <div class="row"><label>备用</label><select id="s-fallback"><option value="">不用备用</option>${opts(draft.fallback)}</select></div>
      <p class="help" style="margin:-4px 0 14px 106px">主服务调不通时自动改用备用。</p>
      <div class="tabs">${PROVIDERS.map(([k, nm]) => `<button class="tab ${k === draftProvider ? 'on' : ''}" data-p="${k}">${nm}${draft.providers[k].api_key ? '<i class="ok" title="已填 Key"></i>' : ''}</button>`).join('')}</div>
      <div class="row"><label>API Key</label><input id="s-key" type="password" value="${esc(p.api_key)}" placeholder="粘贴 ${esc(pname)} 的 API Key" /></div>
      <div class="row"><label>模型</label><div class="inline"><input id="s-model" list="s-models" value="${esc(p.model)}" /><button class="btn sm" id="s-fetch">${icon('refresh')}获取模型列表</button></div></div>
      <datalist id="s-models">${fetched.map((m) => `<option value="${esc(m)}"></option>`).join('')}</datalist>
      <div class="row"><label></label><div class="chips">${MODEL_SUGGEST[draftProvider].map(([m, l]) => `<button class="mini ${m === p.model ? 'on' : ''}" data-model="${esc(m)}">${esc(l)}</button>`).join('')}</div></div>
      ${fetched.length ? `<div class="row"><label></label><select id="s-model-pick"><option value="">从 ${esc(pname)} 的 ${fetched.length} 个模型里选…</option>${fetched.map((m) => `<option ${m === p.model ? 'selected' : ''}>${esc(m)}</option>`).join('')}</select></div>` : ''}
      <div id="s-fetch-msg" class="msg" style="margin:-4px 0 8px 106px"></div>
      <details><summary>高级：接口地址</summary><div class="row"><label>接口地址</label><input id="s-url" value="${esc(p.base_url)}" /></div></details>
      <p class="help">申请 Key：<span style="user-select:all">${esc(KEY_LINKS[draftProvider])}</span>（复制到浏览器打开）</p>
      <div style="margin-top:12px"><button class="btn" id="s-test">用例句测试</button></div>
      <div id="s-test-msg" class="msg"></div>
    </section>
    <section data-tab="todo">
      <h3>${icon('inbox')}没写时间的待办</h3>
      <p class="desc">比如「L-SLA-261126-FT 得发货了」，没说哪天几点。</p>
      <label class="radio ${!draft.no_time_today ? 'on' : ''}"><input type="radio" name="s-notime" value="later" ${!draft.no_time_today ? 'checked' : ''} /><div><div class="t">放进「待安排」，不提醒</div><div class="d">想好时间再设置。</div></div></label>
      <label class="radio ${draft.no_time_today ? 'on' : ''}"><input type="radio" name="s-notime" value="today" ${draft.no_time_today ? 'checked' : ''} /><div><div class="t">今天 17:00 提醒</div><div class="d">过了 17:00 记的，就明天 9:00 提醒。</div></div></label>
    </section>
    <section data-tab="todo">
      <h3>${icon('layers')}分类</h3>
      <p class="desc">AI 会从这些分类里选。改名后，已有的待办跟着改；删除后，那些待办变成未分类。也可以在左边栏「分类」旁点 + 添加。</p>
      <div class="cat-list">${cats.map((c, i) => `<div class="cat-row" data-cat="${esc(c)}">
        <i class="dot" style="--c:${catColor(i)}"></i><input class="s-cat" data-old="${esc(c)}" value="${esc(c)}" maxlength="12" />
        <span class="n">${n[c] ? n[c] + ' 条' : ''}</span>
        <button class="icon-btn xs" data-cat-move="-1" title="上移" ${i === 0 ? 'disabled' : ''}>${icon('up')}</button>
        <button class="icon-btn xs" data-cat-move="1" title="下移" ${i === cats.length - 1 ? 'disabled' : ''}>${icon('down')}</button>
        <button class="icon-btn xs danger" data-cat-del title="删除">${icon('trash')}</button></div>`).join('')}
        <div class="cat-row"><i class="dot" style="--c:${catColor(cats.length)}"></i><input id="s-cat-new" placeholder="新分类名，回车添加" maxlength="12" /><button class="btn sm" id="s-cat-add">添加</button></div>
      </div>
      <div id="s-cat-msg" class="msg"></div>
    </section>
    <section data-tab="assist">
      <h3>${icon('sparkle')}AI 助手</h3>
      <p class="desc">每天早上的简报、拖延提醒、起草周计划、语音记一条。设置了 AI 由 AI 来写；没设置也会按本地规则提醒你。</p>
      <div class="row top"><label>每天早上</label><div class="checks">
        <label class="switch-row"><input id="s-brief" type="checkbox" ${draft.brief_on ? 'checked' : ''} />每天 <input id="s-brief-time" class="time" type="time" value="${esc(draft.brief_time || '10:00')}" /> 弹出今日简报和 AI 洞察</label>
        <div class="help" style="margin:0">今天要做的、优先级高的、过期的、该跟进的客户，哪天排太满、待安排的建议放哪天；周一还有每周洞察。</div>
      </div></div>
      <div class="row top"><label>优先级</label><div class="checks">
        <label class="switch-row"><input id="s-prio" type="checkbox" ${draft.prio_on !== false ? 'checked' : ''} />在每条待办前标「高 / 中 / 低」（只标出来，不改顺序）</label>
        <div class="help" style="margin:0">看截止时间、拖了几天、往后推了几次、是不是跟报价 / 付款 / 发货有关。设置了 AI 由 AI 判断；右键一条可以自己改。</div>
      </div></div>
      <div class="row"><label>超载提醒</label><div class="inline stale">一天排了超过 <input id="s-over" class="num" type="number" min="0" max="50" value="${draft.overload_max ?? 8}" /> 件，就提醒我挪一些（0 是不提醒）</div></div>
      <div class="row top"><label>下班收尾</label><div class="checks">
        <label class="switch-row"><input id="s-wrap" type="checkbox" ${draft.wrapup_on ? 'checked' : ''} />每天 <input id="s-wrap-time" class="time" type="time" value="${esc(draft.wrapup_time)}" /> 把今天没做完的列出来，一条条选「明天」「本周」「不做了」</label>
        <label class="switch-row"><input id="s-wrap-wk" type="checkbox" ${draft.wrapup_weekend ? 'checked' : ''} />周末也提醒</label>
        <div class="help" style="margin:0">随时想收尾，也可以在${IS_MAC ? '菜单栏' : '托盘'}图标的菜单里点「下班收尾」。</div>
      </div></div>
      <div class="row"><label>拖延提醒</label><div class="inline stale">客户超过 <input id="s-stale" class="num" type="number" min="1" max="90" value="${draft.stale_days}" /> 天没动静，就在简报里提醒我跟进</div></div>
      <p class="help" style="margin:-4px 0 0 106px">待办往后推了 3 次、过期 3 天以上的，也会在简报里提醒。</p>
      <div class="row top"><label>语音记一条</label><div class="voice-note">${voiceNote(draft)}</div></div>
    </section>
    <section data-tab="plan">
      <h3>${icon('target')}周计划</h3>
      <p class="desc">每周一张，照你的「本周工作台」分成几栏。栏目改名后，以前几周的也跟着改；删除一栏只删这周和以后的，以前几周的翻回去还能看到。</p>
      <div class="cat-list">${psecs.map((c, i) => `<div class="cat-row" data-psec="${esc(c)}">
        <span class="psec-no">${i + 1}</span><input class="s-psec" data-old="${esc(c)}" value="${esc(c)}" maxlength="16" />
        <button class="icon-btn xs" data-psec-move="-1" title="上移" ${i === 0 ? 'disabled' : ''}>${icon('up')}</button>
        <button class="icon-btn xs" data-psec-move="1" title="下移" ${i === psecs.length - 1 ? 'disabled' : ''}>${icon('down')}</button>
        <button class="icon-btn xs danger" data-psec-del title="删除" ${psecs.length <= 1 ? 'disabled' : ''}>${icon('trash')}</button></div>`).join('')}
        <div class="cat-row"><span class="psec-no">${psecs.length + 1}</span><input id="s-psec-new" placeholder="新栏目名，回车添加" maxlength="16" /><button class="btn sm" id="s-psec-add">添加</button></div>
      </div>
      <div id="s-psec-msg" class="msg"></div>
      <div class="row" style="margin-top:14px"><label>提醒</label><div class="checks">
        <label class="switch-row"><input id="s-plan-mon" type="checkbox" ${draft.plan_monday ? 'checked' : ''} />周一 9:00 提醒我定本周计划（上周没做完的会自动带过来）</label>
        <label class="switch-row"><input id="s-plan-fri" type="checkbox" ${draft.plan_friday ? 'checked' : ''} />周五 17:00 提醒我回顾这一周</label>
        <label class="switch-row"><input id="s-plan-sync" type="checkbox" ${draft.plan_sync ? 'checked' : ''} />分类和栏目名字对得上的（比如「待发货」「待付款」），本周有日期的待办自动同步进周计划，两边打勾一起变</label>
      </div></div>
    </section>
    <section data-tab="look">
      <h3>${icon('sun')}外观</h3>
      <p class="desc">点一下就生效，主窗口、桌面小窗、提醒和记一条的输入框一起变。</p>
      <div class="row"><label>颜色</label><div class="seg look-seg">${[['system', '跟随系统'], ['light', '浅色'], ['dark', '深色']].map(([k, l]) => `<button class="${state.settings.theme === k ? 'on' : ''}" data-look="theme" data-v="${k}">${l}</button>`).join('')}</div></div>
      <div class="row"><label>主题色</label><div class="swatches">${ACCENT_NAMES.map(([k, l]) => `<button class="sw ${state.settings.accent === k ? 'on' : ''}" data-look="accent" data-v="${k}" title="${l}" style="--c:${k === 'blue' ? '#3b6cf6' : ACCENTS[k][0][0]}"><i></i><span>${l}</span></button>`).join('')}</div></div>
      <div class="row"><label>字号</label><div class="seg look-seg">${[['s', '小'], ['m', '标准'], ['l', '大'], ['xl', '特大']].map(([k, l]) => `<button class="${state.settings.font_size === k ? 'on' : ''}" data-look="font_size" data-v="${k}">${l}</button>`).join('')}</div></div>
    </section>
    <section data-tab="look">${colorSection()}</section>
    <section data-tab="look">
      <h3>${icon('settings')}快捷键与启动</h3>
      <p class="desc">在任何软件里都能按的快捷键。点一下框，再按下想用的组合键；${IS_MAC ? '⌘、⌥、⌃' : 'Ctrl、Alt'} 至少按一个。改完点最下面的「保存设置」。</p>
      ${[['s-hotkey', '记一条', draft.hotkey, false], ['s-hotkey-main', '打开主窗口', draft.hotkey_main, true], ['s-hotkey-widget', '桌面小窗', draft.hotkey_widget, true]].map(([id, l, v, opt]) => `<div class="row"><label>${l}</label><div class="inline">
        <input id="${id}" class="hk" readonly data-raw="${esc(v)}" value="${esc(hotkeyLabel(v))}" placeholder="${opt ? '不用（点这里设置）' : '点这里设置'}" />
        ${opt ? `<button class="btn sm ghost" data-hk-clear="${id}" ${v ? '' : 'disabled'}>不用</button>` : ''}</div></div>`).join('')}
      <div id="s-hk-msg" class="msg" style="margin:-4px 0 8px 106px"></div>
      <div class="row"><label>主窗口里</label><div class="keys"><span><span class="kbd">/</span> 或 <span class="kbd">${IS_MAC ? '⌘' : 'Ctrl'} N</span> 记一条</span><span><span class="kbd">${IS_MAC ? '⌘' : 'Ctrl'} F</span> 搜索</span><span><span class="kbd">Esc</span> 取消</span></div></div>
      <div class="row"><label>列表里</label><div class="keys"><span><span class="kbd">↑</span> <span class="kbd">↓</span> 选一条</span><span><span class="kbd">空格</span> 完成</span><span><span class="kbd">F</span> 已跟进</span><span><span class="kbd">T</span> 推到明天</span><span><span class="kbd">E</span> 改时间</span><span><span class="kbd">D</span> 详情</span><span><span class="kbd">P</span> 置顶</span></div></div>
      <div class="row"><label>拖一拖</label><div class="keys"><span>把待办拖到左边的「今天」「未来」（明天）、某个分类或日历上的一天，就改到那里</span><span>周计划的一行可以上下拖着排顺序</span></div></div>
      <div class="row top"><label>桌面小窗</label><div class="checks">
        <label class="switch-row"><input id="s-widget" type="checkbox" ${state.settings.widget_on ? 'checked' : ''} />在桌面角落显示今天的待办和在小窗里记的，可以直接打勾、直接记一条</label>
        <label class="switch-row"><input id="s-widget-top" type="checkbox" ${state.settings.widget_top ? 'checked' : ''} />钉在最前面，不被别的窗口挡住</label>
        <div class="help" style="margin:0">小窗拖顶上那一条就能挪位置，拉边缘改大小，下次打开还在原处；右上角能换颜色、调透明度，能收成一条竖线。${IS_MAC ? '菜单栏' : '托盘'}图标的菜单里也能打开、收起。</div>
      </div></div>
      <div class="row"><label>开机启动</label><div><label class="switch-row"><input id="s-auto" type="checkbox" ${draft.autostart ? 'checked' : ''} />开机后自动在后台运行，提醒不会漏</label><div id="s-auto-state" class="help"></div></div></div>
      <div class="row top"><label>关掉窗口</label><div class="help" style="margin:0">关掉主窗口不会退出，随手记留在${IS_MAC ? '屏幕顶上的菜单栏' : '任务栏右下角的托盘'}里继续提醒。要彻底退出，在图标上${IS_MAC ? '点一下' : '右键'} →「退出」。${IS_MAC ? '' : '<br>看不到图标的话，点任务栏右下角的 ^，把随手记的图标拖到任务栏上，以后一眼就能看到有几件过期。'}</div></div>
    </section>
    <section data-tab="data">
      <h3>${icon('database')}数据备份</h3>
      <p class="desc">每天自动备份一份，保留最近 30 天。误删了、改乱了、换了电脑，都能从备份恢复。</p>
      <div id="s-backup"><div class="muted small">正在读取备份…</div></div>
    </section>
    <section data-tab="data">
      <h3>${icon('download')}导出</h3>
      <p class="desc">所有待办（包括已完成的）和每周的计划导出成表格，可以用 Excel 打开、筛选、打印。</p>
      <div class="inline"><button class="btn sm" data-bk="export-xlsx">${icon('download')}导出 Excel</button><button class="btn sm" data-bk="export-csv">导出 CSV</button></div>
    </section>
    <section data-tab="about">
      <h3>${icon('refresh')}版本与更新</h3>
      <div class="inline"><span>当前版本 <b id="s-version"></b></span><button class="btn sm" id="s-check">检查更新</button></div>
      <div id="s-update-msg" class="msg"></div>
      <p class="help">软件每 6 小时自动检查一次，有新版本会在主窗口顶部提示，点一下就能更新。</p>
    </section>
    <div class="save-bar"><button class="btn primary" id="s-save">保存设置</button><span id="s-save-msg" class="msg"></span></div>
  </div>`;
  showSetTab(tab);
  fillVersion();
  fillBackup();
  fillAutostart();
}

// ---------- 外观：优先级底色、分类颜色 ----------
const PRIO_ROWS = [['high', '高'], ['mid', '中'], ['low', '低']];
function pickRow(attr, key, cur, withNone, dfltLabel) {
  const first = withNone
    ? `<button class="none ${!cur ? 'on' : ''}" ${attr}="${esc(key)}" data-v="" title="不加底色"></button>`
    : `<button class="dflt ${!cur ? 'on' : ''}" ${attr}="${esc(key)}" data-v="" title="按顺序的默认颜色">${dfltLabel}</button>`;
  return `<div class="pick">${first}${PICK_COLORS.map(([c, l]) => `<button class="${cur === c ? 'on' : ''}" ${attr}="${esc(key)}" data-v="${c}" title="${l}" style="--c:${c}"></button>`).join('')}</div>`;
}
function colorSection() {
  const s = state.settings;
  const pc = s.prio_colors || {};
  const tint = s.prio_tint || 'm';
  const sample = [['high', 'GB-LC 这个客户下周三给报价'], ['mid', 'IL-SLA 这个客户下周二跟进'], ['low', '整理上个月的报价单']];
  return `<h3>${icon('palette')}优先级和分类的颜色</h3>
    <p class="desc">待办整行按优先级加一层淡淡的底色，重点一眼就能看出来。点一下就生效；选第一个「无」，这一级就不加底色。${s.prio_on === false ? '<br><b>现在没开「标优先级」</b>，在「提醒和助手」里打开后才有底色。' : ''}</p>
    <div class="color-rows">
      ${PRIO_ROWS.map(([k, l]) => `<div class="color-row"><span class="lbl"><span class="prio p-${k}">${l}</span>优先级</span>${pickRow('data-prio-color', k, pc[k], true)}</div>`).join('')}
      <div class="color-row"><span class="lbl">浓淡</span><div class="seg look-seg">${[['s', '淡'], ['m', '标准'], ['l', '明显']].map(([k, l]) => `<button class="${tint === k ? 'on' : ''}" data-tint="${k}">${l}</button>`).join('')}</div></div>
    </div>
    <div class="prio-sample">${sample.map(([k, t]) => `<div class="item pr-${k}"><span class="check"></span><div class="body"><div><span class="prio p-${k}">${PRIO_CN[k]}</span><span class="title">${t}</span></div></div></div>`).join('')}</div>
    <h3 style="margin-top:22px">${icon('layers')}分类颜色</h3>
    <p class="desc">左边栏、列表、日历上的分类圆点用这个颜色。</p>
    <div class="color-rows">${s.categories.map((c, i) => `<div class="color-row"><span class="lbl"><i class="dot" style="--c:${catColor(i)}"></i>${esc(c)}</span>${pickRow('data-cat-color', c, (s.cat_colors || {})[c], false, '默认')}</div>`).join('')}</div>`;
}
async function colorPicked(t) {
  const s = state.settings;
  const args = {};
  if (t.dataset.tint) {
    s.prio_tint = t.dataset.tint;
    args.prioTint = t.dataset.tint;
    t.parentElement.querySelectorAll('button').forEach((b) => b.classList.toggle('on', b === t));
  } else {
    if (t.dataset.prioColor) {
      s.prio_colors = { ...(s.prio_colors || {}), [t.dataset.prioColor]: t.dataset.v };
      args.prioColors = { [t.dataset.prioColor]: t.dataset.v };
    } else {
      const cat = t.dataset.catColor;
      s.cat_colors = { ...(s.cat_colors || {}) };
      if (t.dataset.v) s.cat_colors[cat] = t.dataset.v;
      else delete s.cat_colors[cat];
      args.catColor = [cat, t.dataset.v];
    }
    t.parentElement.querySelectorAll('button').forEach((b) => b.classList.toggle('on', b === t));
  }
  applyLook(s);
  if (args.catColor) {
    const i = s.categories.indexOf(args.catColor[0]);
    const dot = t.closest('.color-row').querySelector('.dot');
    if (dot) dot.style.setProperty('--c', catColor(i));
    renderSide();
  }
  await invoke('set_look', args);
}

// ---------- 备份、恢复、导出 ----------
async function fillAutostart() {
  const el = $('s-auto-state');
  if (!el) return;
  const a = await invoke('autostart_state');
  if (a.on && a.enabled) el.innerHTML = `<span class="ok-text">${icon('check')}已开启：开机后自动在后台运行</span>`;
  else if (a.on) el.innerHTML = `<span class="warn-text">系统里还没登记上。</span><a data-bk="auto-fix">点这里重新开启</a>`;
  else el.innerHTML = '<span class="warn-text">关掉了：电脑重启后要自己打开随手记，否则不会提醒。</span>';
}

function bkWhen(at) {
  if (!at) return '';
  const d = parseDt(at);
  const l = dayLabel(d);
  const day = l === '今天' ? '今天' : l.startsWith('昨天') ? '昨天' : `${d.getMonth() + 1}月${d.getDate()}日`;
  return `${day} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
const BK_KIND = { auto: '每天自动', manual: '手动', before: '恢复前', file: '文件' };

function bkConfirm(b) {
  return `<div class="bk-confirm">${icon('bell')}<div class="grow"><b>用「${esc(bkWhen(b.at) || b.name)}」的备份替换现在的数据？</b>
    <div class="small">里面有 ${b.items} 条待办（${b.open} 条没完成）。现在的数据会先自动备份一份，恢复错了还能恢复回来。</div></div>
    <button class="btn sm primary" data-bk="restore-yes">确认恢复</button><button class="btn sm ghost" data-bk="restore-no">取消</button></div>`;
}

async function fillBackup() {
  const el = $('s-backup');
  if (!el) return;
  const b = (state.backup = await invoke('backup_state'));
  const list = b.list;
  const lastAuto = list[0];
  let h = '';
  if (b.error) h += `<div class="banner">${icon('bell')}<div class="grow">自动备份没成功：${esc(b.error)}。可以换个文件夹试试。</div></div>`;
  h += `<div class="bk-sum">${lastAuto ? `${icon('checkCircle', 'okc')}上次备份 <b>${esc(bkWhen(lastAuto.at))}</b> · 一共 ${list.length} 份` : '还没有备份'}</div>`;
  h += `<div class="row top"><label>备份位置</label><div class="grow"><div class="path" title="${esc(b.dir)}">${esc(b.dir)}</div>
    <div class="inline" style="margin-top:8px"><button class="btn sm" data-bk="open-dir">${icon('folder')}打开文件夹</button><button class="btn sm" data-bk="choose-dir">换个文件夹…</button>${b.default_dir ? '' : '<button class="btn sm ghost" data-bk="reset-dir">改回默认</button>'}</div>
    <div class="help">可以选网盘同步的文件夹（比如 OneDrive、iCloud 云盘、百度网盘），电脑坏了备份也还在。</div></div></div>`;
  h += `<div class="inline" style="margin:4px 0 12px"><button class="btn sm primary" data-bk="now">现在备份一份</button><button class="btn sm" data-bk="pick">从文件恢复…</button></div>`;
  if (state.bkPick) h += bkConfirm(state.bkPick);
  if (list.length) {
    const shown = state.bkAll ? list : list.slice(0, 5);
    h += '<div class="bk-list">' + shown.map((x, i) => {
      const confirm = state.bkRestore === x.path;
      return `<div class="bk-row ${confirm ? 'on' : ''}" data-path="${esc(x.path)}"><span class="bk-at">${esc(bkWhen(x.at))}</span><span class="bk-kind ${x.kind}">${BK_KIND[x.kind] || ''}</span>
        <span class="grow muted">${x.items} 条待办 · ${x.open} 条没完成</span>
        ${confirm ? '' : `<button class="mini" data-bk="restore" title="用这份替换现在的数据">恢复</button>`}</div>${confirm ? bkConfirm(x) : ''}`;
    }).join('') + '</div>';
    if (list.length > 5) h += `<button class="link" data-bk="all">${state.bkAll ? '收起' : `显示全部 ${list.length} 份`}</button>`;
  }
  el.innerHTML = h;
}

async function backupAction(act, btn) {
  if (act === 'now') {
    const b = await invoke('backup_now');
    toast(`已备份 · ${b.items} 条待办`);
    return fillBackup();
  }
  if (act === 'open-dir') return invoke('backup_open_dir');
  if (act === 'choose-dir' || act === 'reset-dir') {
    if (await invoke('backup_choose_dir', { reset: act === 'reset-dir' })) {
      state.settings = await invoke('get_settings');
      toast(act === 'reset-dir' ? '备份改回放在默认文件夹' : '以后备份放在这个文件夹');
    }
    return fillBackup();
  }
  if (act === 'all') { state.bkAll = !state.bkAll; return fillBackup(); }
  if (act === 'pick') {
    const info = await invoke('backup_pick_file');
    if (info) { state.bkPick = info; state.bkRestore = null; }
    return fillBackup();
  }
  if (act === 'restore') { state.bkRestore = btn.closest('.bk-row').dataset.path; state.bkPick = null; return fillBackup(); }
  if (act === 'restore-no') { state.bkRestore = null; state.bkPick = null; return fillBackup(); }
  if (act === 'restore-yes') {
    const path = state.bkPick ? state.bkPick.path : state.bkRestore;
    state.bkRestore = null;
    state.bkPick = null;
    const msg = await invoke('backup_restore', { path });
    state.settings = await invoke('get_settings');
    draft = null;
    renderSettings();
    await renderSide();
    toast(msg);
    return;
  }
  if (act === 'export-xlsx' || act === 'export-csv') {
    const r = await invoke('export_data', { format: act === 'export-csv' ? 'csv' : 'xlsx' });
    if (r) toast(`已导出 ${r.count} 条待办`, false, { action: { label: '打开所在文件夹', fn: () => invoke('reveal_path', { path: r.path }) } });
    return;
  }
  if (act === 'auto-fix') {
    await invoke('autostart_set', { on: true });
    return fillAutostart();
  }
}

async function fillVersion() {
  const v = $('s-version');
  if (v) v.textContent = await invoke('app_version');
}

function readDraft() {
  if (!listEl.querySelector('.settings')) return;
  const p = draft.providers[draftProvider];
  p.api_key = $('s-key').value.trim();
  p.model = $('s-model').value.trim();
  p.base_url = $('s-url').value.trim();
  draft.provider = $('s-provider').value;
  draft.fallback = $('s-fallback').value;
  draft.hotkey = $('s-hotkey').dataset.raw;
  draft.hotkey_main = $('s-hotkey-main').dataset.raw;
  draft.hotkey_widget = $('s-hotkey-widget').dataset.raw;
  draft.autostart = $('s-auto').checked;
  draft.no_time_today = listEl.querySelector('[name=s-notime]:checked').value === 'today';
  draft.plan_monday = $('s-plan-mon').checked;
  draft.plan_friday = $('s-plan-fri').checked;
  draft.plan_sync = $('s-plan-sync').checked;
  draft.brief_on = $('s-brief').checked;
  draft.brief_time = $('s-brief-time').value || '10:00';
  draft.prio_on = $('s-prio').checked;
  const om = parseInt($('s-over').value, 10);
  draft.overload_max = om >= 0 && om <= 50 ? om : 8;
  draft.wrapup_on = $('s-wrap').checked;
  draft.wrapup_time = $('s-wrap-time').value || '18:00';
  draft.wrapup_weekend = $('s-wrap-wk').checked;
  const sd = parseInt($('s-stale').value, 10);
  draft.stale_days = sd >= 1 && sd <= 90 ? sd : 7;
}

function setMsg(id, text, cls = '') {
  const m = $(id);
  if (m) { m.className = 'msg ' + cls; m.textContent = text; }
}

async function psecChanged(p) {
  try {
    state.settings.plan_sections = await p;
    readDraft();
    renderSettings();
  } catch (err) {
    setMsg('s-psec-msg', String(err), 'err');
  }
}

async function catChanged(p) {
  try {
    state.settings.categories = await p;
    readDraft();
    await renderSide();
    renderSettings();
  } catch (err) {
    setMsg('s-cat-msg', String(err), 'err');
  }
}

listEl.addEventListener('click', async (e) => {
  if (state.view !== 'settings') return;
  const bk = e.target.closest('[data-bk]');
  if (bk) {
    try { await backupAction(bk.dataset.bk, bk); } catch (err) { toast(String(err), true); }
    return;
  }
  const t = e.target.closest('button, [data-p]') || e.target;
  if (t.dataset.setTab) {
    const from = SET_TABS.findIndex(([k]) => k === (state.setTab || 'ai'));
    const to = SET_TABS.findIndex(([k]) => k === t.dataset.setTab);
    showSetTab(t.dataset.setTab);
    $('scroll').scrollTop = 0;
    if (from !== to) listEl.querySelectorAll('.settings section[data-tab]:not([hidden])').forEach((sec) => slideIn(sec, to > from ? 1 : -1));
    return;
  }
  if (t.dataset.prioColor || t.dataset.tint || t.dataset.catColor !== undefined) return colorPicked(t);
  if (t.dataset.look) {
    // 外观点了就生效：按钮先变，再让所有窗口跟着变
    t.parentElement.querySelectorAll('button').forEach((b) => b.classList.toggle('on', b === t));
    state.settings[t.dataset.look] = t.dataset.v;
    applyLook(state.settings);
    await invoke('set_look', { [t.dataset.look === 'font_size' ? 'fontSize' : t.dataset.look]: t.dataset.v });
    return;
  }
  if (t.dataset.hkClear) { setHotkeyInput($(t.dataset.hkClear), ''); setMsg('s-hk-msg', '点「保存设置」后生效', 'ok'); return; }
  if (t.dataset.p) { readDraft(); draftProvider = t.dataset.p; return renderSettings(); }
  if (t.dataset.model) { readDraft(); draft.providers[draftProvider].model = t.dataset.model; return renderSettings(); }
  const catRow = t.closest('.cat-row[data-cat]');
  if (catRow && t.dataset.catMove) return catChanged(invoke('move_category', { name: catRow.dataset.cat, delta: Number(t.dataset.catMove) }));
  if (catRow && t.dataset.catDel !== undefined) {
    if (t.dataset.confirm) return catChanged(invoke('delete_category', { name: catRow.dataset.cat }));
    t.dataset.confirm = '1';
    t.outerHTML = `<button class="mini danger" data-cat-del data-confirm="1">确认删除</button>`;
    return;
  }
  const psecRow = t.closest('.cat-row[data-psec]');
  if (psecRow && t.dataset.psecMove) return psecChanged(invoke('plan_section_move', { name: psecRow.dataset.psec, delta: Number(t.dataset.psecMove) }));
  if (psecRow && t.dataset.psecDel !== undefined) {
    const name = psecRow.dataset.psec;
    if (t.dataset.confirm) return psecChanged(invoke('plan_section_delete', { name }));
    const cnt = await invoke('plan_section_count', { name });
    t.outerHTML = `<button class="mini danger" data-psec-del data-confirm="1">${cnt ? `删除（这周的 ${cnt} 行一起删）` : '确认删除'}</button>`;
    return;
  }
  if (t.id === 's-psec-add') {
    const v = $('s-psec-new').value.trim();
    if (v) return psecChanged(invoke('plan_section_add', { name: v }));
    return;
  }
  if (t.id === 's-cat-add') {
    const v = $('s-cat-new').value.trim();
    if (v) return catChanged(invoke('add_category', { name: v }));
    return;
  }
  if (t.id === 's-fetch') {
    readDraft();
    setMsg('s-fetch-msg', '正在获取…');
    try {
      const ids = await invoke('list_models', { cfg: draft.providers[draftProvider] });
      state.models[draftProvider] = ids;
      renderSettings();
      setMsg('s-fetch-msg', ids.length ? `找到 ${ids.length} 个模型，在上面的下拉框里选。` : '没有取到模型。', ids.length ? 'ok' : 'err');
    } catch (err) { setMsg('s-fetch-msg', String(err), 'err'); }
    return;
  }
  if (t.id === 's-check') {
    setMsg('s-update-msg', '检查中…');
    try {
      const u = await invoke('check_update');
      state.update = u;
      if (u) { const m = $('s-update-msg'); m.className = 'msg ok'; m.innerHTML = `有新版本 ${esc(u.version)}。<a data-act="install-update">现在更新</a>`; }
      else setMsg('s-update-msg', '已经是最新版本。');
    } catch (err) { setMsg('s-update-msg', String(err), 'err'); }
    return;
  }
  if (e.target.closest('[data-act="install-update"]')) return installUpdate();
  if (t.id === 's-test') {
    readDraft();
    setMsg('s-test-msg', '测试中…');
    try { setMsg('s-test-msg', await invoke('test_ai', { cfg: draft.providers[draftProvider] }), 'ok'); }
    catch (err) { setMsg('s-test-msg', '不能用：' + err, 'err'); }
    return;
  }
  if (t.id === 's-save') {
    readDraft();
    try {
      await invoke('save_settings', { s: draft });
      state.settings = await invoke('get_settings');
      state.hotkeyError = await invoke('hotkey_error');
      draft = null;
      renderSettings();
      await renderSide();
      setMsg('s-save-msg', '已保存', 'ok');
    } catch (err) { setMsg('s-save-msg', String(err), 'err'); }
  }
});

// 快捷键录入：框里按下组合键就记下来
listEl.addEventListener('keydown', (e) => {
  const t = e.target;
  if (state.view !== 'settings' || !t.classList || !t.classList.contains('hk')) return;
  if (e.key === 'Tab') return;
  e.preventDefault();
  e.stopPropagation();
  if (e.key === 'Escape') { t.blur(); return; }
  if ((e.key === 'Backspace' || e.key === 'Delete') && t.id !== 's-hotkey') { setHotkeyInput(t, ''); return; }
  if (['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) { t.value = '…' + hotkeyLabel([e.metaKey && (IS_MAC ? 'Command' : 'Super'), e.ctrlKey && 'Control', e.altKey && 'Alt', e.shiftKey && 'Shift'].filter(Boolean).join('+')); return; }
  const raw = hotkeyFromEvent(e);
  if (raw === null) { setMsg('s-hk-msg', '这个键不能用，换一个试试', 'err'); return; }
  if (raw === '') { setMsg('s-hk-msg', `要和 ${IS_MAC ? '⌘、⌥ 或 ⌃' : 'Ctrl 或 Alt'} 一起按，免得打字时误触`, 'err'); return; }
  setHotkeyInput(t, raw);
  setMsg('s-hk-msg', '记下了，点「保存设置」后生效', 'ok');
  t.blur();
}, true);
listEl.addEventListener('focusin', (e) => {
  const t = e.target;
  if (t.classList && t.classList.contains('hk')) { t.dataset.prev = t.value; t.value = ''; t.placeholder = '按下新的组合键…'; }
});
listEl.addEventListener('focusout', (e) => {
  const t = e.target;
  if (t.classList && t.classList.contains('hk')) {
    t.value = hotkeyLabel(t.dataset.raw);
    t.placeholder = t.id === 's-hotkey' ? '点这里设置' : '不用（点这里设置）';
  }
});
function setHotkeyInput(t, raw) {
  t.dataset.raw = raw;
  t.value = hotkeyLabel(raw);
  const clear = listEl.querySelector(`[data-hk-clear="${t.id}"]`);
  if (clear) clear.disabled = !raw;
}

listEl.addEventListener('change', (e) => {
  if (state.view !== 'settings') return;
  const t = e.target;
  if (t.id === 's-provider') { readDraft(); draftProvider = draft.provider; renderSettings(); }
  else if (t.id === 's-model-pick' && t.value) { $('s-model').value = t.value; }
  else if (t.name === 's-notime') { readDraft(); renderSettings(); }
  else if (t.id === 's-widget') invoke('widget_set', { on: t.checked, top: null });
  else if (t.id === 's-widget-top') invoke('widget_set', { on: null, top: t.checked });
  else if (t.classList.contains('s-cat')) {
    const v = t.value.trim();
    if (v && v !== t.dataset.old) catChanged(invoke('rename_category', { old: t.dataset.old, new: v }));
    else t.value = t.dataset.old;
  } else if (t.classList.contains('s-psec')) {
    const v = t.value.trim();
    if (v && v !== t.dataset.old) psecChanged(invoke('plan_section_rename', { old: t.dataset.old, new: v }));
    else t.value = t.dataset.old;
  }
});
listEl.addEventListener('keydown', (e) => {
  if (state.view !== 'settings' || e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
  if (e.target.id === 's-cat-new' && e.target.value.trim()) catChanged(invoke('add_category', { name: e.target.value.trim() }));
  else if (e.target.id === 's-psec-new' && e.target.value.trim()) psecChanged(invoke('plan_section_add', { name: e.target.value.trim() }));
  else if (e.target.classList.contains('s-cat') || e.target.classList.contains('s-psec')) e.target.blur();
});

// ---------- 回顾 ----------
const MILESTONES = { streak: [3, 7, 30, 100], total: [10, 100, 500, 1000] };

async function renderReview() {
  const tok = renderSeq;
  const s = (state.stats = await invoke('stats', { start: heatStart() }));
  if (tok !== renderSeq) return;
  const days = s.days;
  const t = (new Date().getDay() + 6) % 7;
  const sum = (a, k) => a.reduce((x, d) => x + d[k], 0);
  const lastWeek = days.slice(-(t + 8), -(t + 1));
  const doneToday = days.length ? days[days.length - 1].done : 0;
  const tile = (ic, label, value, unit, sub, cls = '') =>
    `<div class="tile ${cls}"><div class="tl">${icon(ic)}${label}</div><div class="tv">${value}<small>${unit}</small></div><div class="ts">${sub}</div></div>`;
  const streakSub = s.recorded_today
    ? (s.streak >= s.best_streak && s.streak > 1 ? '这是你最长的一次' : `最长 ${s.best_streak} 天`)
    : s.streak ? `今天记一条就是 ${s.streak + 1} 天` : '今天记一条，开始连续记录';
  const rate = s.on_time_rate == null ? '—' : Math.round(s.on_time_rate * 100);
  let h = '<div class="tiles">' +
    tile('flame', '连续记录', s.streak, '天', streakSub, s.recorded_today ? 'hot' : '') +
    tile('edit', '本周记录', s.week_created, '条', `上周 ${sum(lastWeek, 'created')} 条`) +
    tile('checkCircle', '本周完成', s.week_done, '件', `今天完成 ${doneToday} 件`) +
    tile('clock', '按时完成', rate, s.on_time_rate == null ? '' : '%', s.on_time_rate == null ? '最近 30 天还没有数据' : '最近 30 天') +
    '</div>';
  h += (await weekCard()) + (await periodCard());
  if (tok !== renderSeq) return;

  // 热力图：格子大小固定，宽度能放几周就放几周
  const avail = listEl.clientWidth - 40 - 28;
  const W = Math.max(12, Math.min(HEAT_WEEKS, Math.floor((avail + 4) / 19)));
  const list = heatWeeks(days, W);
  const mode = state.heatMode;
  const shown = list.filter(Boolean);
  const total = sum(shown, mode === 'done' ? 'done' : 'created');
  const activeDays = shown.filter((d) => (mode === 'done' ? d.done : d.created) > 0).length;
  let months = '';
  let lastCol = -9;
  for (let w = 0; w < W; w++) {
    const col = list.slice(w * 7, w * 7 + 7).filter(Boolean);
    if (!col.length) continue;
    const first = col.find((d) => d.date.slice(8) === '01') || (w === 0 ? col[0] : null);
    if (!first || w - lastCol < 3) continue;
    const m = Number(first.date.slice(5, 7));
    months += `<span style="grid-column:${w + 1} / span ${Math.min(3, W - w)}">${m === 1 ? first.date.slice(0, 4) + '年' : ''}${m}月</span>`;
    lastCol = w;
  }
  const verb = mode === 'done' ? '完成' : '记';
  h += `<div class="card heat-card">
    <div class="card-head"><h3>${verb === '记' ? '记录' : '完成'}热力图</h3>
      <span class="sub">最近 ${W} 周有 ${activeDays} 天${verb === '记' ? '记了' : '完成了'}待办，一共 ${total} ${verb === '记' ? '条' : '件'}</span>
      <div class="spacer"></div>
      <div class="seg"><button class="${mode === 'created' ? 'on' : ''}" data-act="heat-mode" data-mode="created">记录</button><button class="${mode === 'done' ? 'on' : ''}" data-act="heat-mode" data-mode="done">完成</button></div></div>
    <div class="heat-grid" style="--w:${W}">
      <div></div><div class="heat-months">${months}</div>
      <div class="heat-wd"><span></span><span>一</span><span></span><span>三</span><span></span><span>五</span><span></span></div>
      <div class="heat big">${heatCells(list, mode)}</div>
    </div>
    <div class="heat-foot"><span>每格是一天，鼠标移到格子上看那天${verb}了几${verb === '记' ? '条' : '件'}</span><div class="spacer"></div>
      <span>少</span>${[0, 1, 2, 3, 4].map((l) => `<i class="hc l${l}"></i>`).join('')}<span>多</span></div>
  </div>`;

  // 分类分布
  const cats = s.categories;
  const max = cats.length ? cats[0][1] : 0;
  const catTotal = cats.reduce((x, c) => x + c[1], 0);
  h += `<div class="card">
    <div class="card-head"><h3>最近 30 天记了什么</h3><span class="sub">${catTotal ? `${catTotal} 条有分类` : ''}</span></div>
    ${cats.length ? cats.map(([name, n]) => `<div class="bar-row">
      <span class="bl"><i class="dot" style="--c:${catColor(catIndex(name))}"></i>${esc(name)}</span>
      <span class="track"><i style="width:${Math.max(3, (n / max) * 100).toFixed(1)}%;--c:${catColor(catIndex(name))}"></i></span>
      <span class="bv">${n}</span></div>`).join('') : '<div class="muted small">最近 30 天还没有分好类的待办。设置好 AI 后，记下的话会自动分类。</div>'}
  </div>`;

  // 里程碑：连续记录（按最长一次算）和累计记录各 4 个，下一个没达成的显示进度
  const msVal = { streak: s.best_streak, total: s.total_created };
  const msUnit = { streak: '天', total: '条' };
  const all = Object.values(MILESTONES).flat().length;
  const got = Object.entries(MILESTONES).reduce((x, [k, list]) => x + list.filter((n) => msVal[k] >= n).length, 0);
  const nexts = Object.entries(MILESTONES).map(([k, list]) => [k, list.find((n) => msVal[k] < n)]).filter(([, n]) => n);
  const nextText = nexts.length
    ? '下一个：' + nexts.map(([k, n]) => `${k === 'streak' ? '连续' : '记满'} ${n} ${msUnit[k]}（还差 ${n - msVal[k]}）`).join('、')
    : '全部达成了';
  h += `<div class="card"><div class="card-head"><h3>里程碑</h3><span class="sub">已达成 ${got} / ${all} · ${nextText}</span></div>` +
    Object.entries(MILESTONES).map(([k, list]) => {
      const v = msVal[k];
      const next = list.find((n) => v < n);
      return `<div class="ms-row"><span class="ms-label">${k === 'streak' ? '连续记录' : '累计记录'}</span><div class="badges">` +
        list.map((n) => {
          const ok = v >= n;
          const bar = n === next ? `<i class="bp" style="width:${((v / n) * 100).toFixed(1)}%"></i>` : '';
          const t = ok ? '已达成' : `现在 ${v} ${msUnit[k]}，还差 ${n - v} ${msUnit[k]}`;
          return `<div class="badge ${ok ? 'ok' : ''} ${k}" title="${t}">${icon(k === 'streak' ? 'flame' : 'award')}<span>${n} ${msUnit[k]}</span>${bar}</div>`;
        }).join('') + '</div></div>';
    }).join('') + '</div>';

  h += `<p class="foot-note">一共记了 ${s.total_created} 条，完成了 ${s.total_done} 件。最长连续记录 ${s.best_streak} 天。</p>`;
  listEl.innerHTML = h;
}

let resizeTimer;
window.addEventListener('resize', () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => { if (state.view === 'review' && !state.query) renderReview(); }, 150);
});

// ---------- 日历 ----------
async function renderCalendar() {
  const today = new Date();
  if (!state.calMonth) state.calMonth = new Date(today.getFullYear(), today.getMonth(), 1);
  if (!state.calSel) state.calSel = ymd(today);
  const m = state.calMonth;
  // 从这个月 1 号所在那周的周一开始，画 6 周
  const start = new Date(m.getFullYear(), m.getMonth(), 1 - ((m.getDay() + 6) % 7));
  const end = new Date(start.getFullYear(), start.getMonth(), start.getDate() + 42);
  const tok = renderSeq;
  await ensureHolidays();
  const items = await invoke('list_range', { start: ymd(start), end: ymd(end) });
  let evs = [];
  try { evs = await invoke('event_list', { start: ymd(start), end: ymd(new Date(end.getFullYear(), end.getMonth(), end.getDate() - 1)) }); } catch (e) { /* 取不到就只是不显示 */ }
  await loadDetail(items);
  if (tok !== renderSeq) return;
  const byDate = {};
  for (const it of items) (byDate[it.due_at.slice(0, 10)] ||= []).push(it);
  state.calData = { start, m, byDate, evs };
  paintCalendar();
}

// 日历格子（自己加的事件画成彩色的条，跨几天就连几格）
function calGridHtml() {
  const { start, m, byDate, evs } = state.calData;
  const today = new Date();
  const lay = evLayout(evWithDraft(evs), start, 42);
  let h = '<div class="cal">' + ['一', '二', '三', '四', '五', '六', '日'].map((w) => `<div class="cal-wd">周${w}</div>`).join('');
  for (let i = 0; i < 42; i++) {
    const d = new Date(start.getFullYear(), start.getMonth(), start.getDate() + i);
    const key = ymd(d);
    const list = byDate[key] || [];
    const info = dayInfo(d);
    const ev = evCellHtml(lay[i], i);
    const cls = ['cal-day', d.getMonth() !== m.getMonth() ? 'other' : '', key === ymd(today) ? 'today' : '', key === state.calSel ? 'sel' : '',
      info.off ? 'off' : '', info.work ? 'work' : '', ev.tint ? 'has-ev' : ''].join(' ');
    const chips = list.slice(0, 3).map((it) => {
      const c = it.done ? 'done' : isOverdue(it) ? 'overdue' : it.needs_review ? 'review' : '';
      ITEM_CACHE.set(it.id, it);
      return `<div class="chip ${c}" data-id="${it.id}" title="${esc(it.title)} · 可以拖到别的日子">${esc(it.title)}</div>`;
    }).join('');
    const moreN = Math.max(0, list.length - 3);
    const more = moreN || ev.hidden ? `<div class="more">${[moreN && `还有 ${moreN} 件`, ev.hidden && `${ev.hidden} 个事件`].filter(Boolean).join(' · ')}</div>` : '';
    const hol = info.off ? `<span class="hol off" title="${esc(info.off)}放假">休</span>` : info.work ? `<span class="hol work" title="${esc(info.work)}调休，要上班">班</span>` : '';
    const tipText = [info.lunar && '农历' + info.lunar, info.festName, info.off && info.off + '放假', info.work && info.work + '调休上班'].filter(Boolean).join(' · ');
    h += `<div class="${cls}" data-act="cal-day" data-date="${key}" title="${esc(tipText)}" ${ev.tint ? `style="--tint:${ev.tint}"` : ''}><div class="num"><b>${d.getDate()}</b><span class="lu ${info.fest ? 'fest' : info.term ? 'term' : ''}">${esc(info.text)}</span>${hol}</div>${ev.html}${chips}${more}</div>`;
  }
  return h + '</div>';
}

function paintCalendar() {
  const { byDate, evs } = state.calData;
  let h = banners() + calGridHtml();
  const sel = parseDt(state.calSel + ' 00:00:00');
  const dayItems = (byDate[state.calSel] || []).slice().sort((a, b) => a.done - b.done);
  const selInfo = dayInfoLine(sel);
  h += sec(dayTitle(sel) + (selInfo ? ' · ' + selInfo : ''), dayItems.length ? `${dayItems.length} 件 · 在上面记一条会记在这天` : '在上面记一条会记在这天');
  h += evDaySection(evs, state.calSel);
  h += dayItems.length ? box(dayItems, true) : '<div class="empty" style="padding:20px 0">这天没有待办</div>';
  listEl.innerHTML = h;
  afterRender();
}

// ---------- 主窗口置顶 ----------
function renderOnTop() {
  const b = $('ontop');
  const on = !!(state.settings && state.settings.main_on_top);
  b.classList.toggle('on', on);
  b.title = on ? '已固定在最前，点一下取消' : '固定在最前：让这个窗口一直显示在其他窗口上面';
  b.innerHTML = icon('pin');
}

$('ontop').addEventListener('click', async () => {
  const on = !state.settings.main_on_top;
  await invoke('set_main_on_top', { on });
  state.settings = await invoke('get_settings');
  renderOnTop();
  toast(on ? '窗口已固定在最前' : '已取消固定');
});

// ---------- 自动更新 ----------
async function installUpdate() {
  if (state.updating) return;
  state.updating = true;
  await renderList();
  try {
    const msg = await invoke('install_update');
    if (msg) {
      state.updating = false;
      state.updateMsg = msg;
      await renderList();
    }
  } catch (err) {
    state.updating = false;
    await renderList();
    toast(String(err), true);
  }
}

async function init() {
  // 后台还没准备好时重试几次，不让整个页面空白
  for (let i = 0; ; i++) {
    try {
      state.settings = await invoke('get_settings');
      break;
    } catch (err) {
      if (i >= 30) throw err;
      await new Promise((r) => setTimeout(r, 200));
    }
  }
  state.update = await invoke('pending_update');
  state.hotkeyError = await invoke('hotkey_error');
  // 先挂上监听再显示，免得中间新记的待办没刷新出来
  await listen('items-changed', refreshSoon);
  await listen('update-available', (e) => { state.update = e.payload; refresh(); });
  // 提醒弹窗上点了「打开周计划」
  await listen('open-view', (e) => go(e.payload));
  // 桌面小窗里点了一条：跳到这一条
  await listen('reveal-item', async (e) => {
    const id = e.payload;
    const all = [...(await invoke('list_items', { view: 'all', category: null, query: null })), ...(await invoke('list_items', { view: 'done', category: null, query: null }))];
    const it = all.find((i) => i.id === id);
    if (it) revealItem(it);
  });
  // 托盘菜单里改了开机启动、恢复了备份：设置跟着变
  await listen('settings-changed', async () => {
    state.settings = await invoke('get_settings');
    if (state.view === 'settings' && draft) {
      draft.autostart = state.settings.autostart;
      draft.backup_dir = state.settings.backup_dir;
      const a = $('s-auto');
      if (a) a.checked = state.settings.autostart;
      const w = $('s-widget');
      if (w) { w.checked = state.settings.widget_on; $('s-widget-top').checked = state.settings.widget_top; }
      fillAutostart();
    }
  });
  await refresh();
  setInterval(refreshSoon, 60000);
  window.__qnReady = true;
}
init();

// 自检脚本只在自检时才载入，平时不占地方
invoke('selftest_mode').then((on) => {
  if (!on) return;
  window.__qnSelftest = true;
  const s = document.createElement('script');
  s.src = 'selftest.js';
  document.body.appendChild(s);
}).catch(() => {});
