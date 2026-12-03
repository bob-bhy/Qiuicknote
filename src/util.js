// 页面出错时在顶部显示红条，方便截图反馈
window.__qnErrors = [];
function showError(msg) {
  window.__qnErrors.push(String(msg));
  let bar = document.getElementById('errbar');
  if (!bar) {
    bar = document.createElement('div');
    bar.id = 'errbar';
    bar.className = 'errbar';
    document.body.prepend(bar);
  }
  bar.textContent = '出错了（请截图发给开发者）：' + msg;
}
window.addEventListener('error', (e) => showError(`${e.message} @${(e.filename || '').split('/').pop()}:${e.lineno}`));
window.addEventListener('unhandledrejection', (e) => showError((e.reason && e.reason.message) || e.reason));

// 三个窗口共用的小工具
const IS_MAC = /Mac/i.test(navigator.platform || navigator.userAgent);
const WD = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];

function parseDt(s) {
  if (!s) return null;
  const [d, t = '00:00:00'] = s.split(' ');
  const [y, m, dd] = d.split('-').map(Number);
  const [h, mi] = t.split(':').map(Number);
  return new Date(y, m - 1, dd, h, mi);
}

function pad(n) { return String(n).padStart(2, '0'); }

function dayLabel(d) {
  const now = new Date();
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const day = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const diff = Math.round((day - today) / 86400000);
  const md = `${d.getMonth() + 1}月${d.getDate()}日 ${WD[d.getDay()]}`;
  if (diff === 0) return '今天';
  if (diff === 1) return '明天 ' + md;
  if (diff === 2) return '后天 ' + md;
  if (diff === -1) return '昨天 ' + md;
  return md;
}

function fmtWhen(item) {
  if (item.kind === 'none' || !item.due_at) return '待安排';
  const d = parseDt(item.due_at);
  return `${dayLabel(d)} ${pad(d.getHours())}:${pad(d.getMinutes())}${item.kind === 'deadline' ? ' 前' : ''}`;
}

function isOverdue(item) {
  return !item.done && item.kind !== 'none' && item.due_at && parseDt(item.due_at) < new Date();
}

function overdueText(item) {
  const mins = Math.floor((new Date() - parseDt(item.due_at)) / 60000);
  if (mins < 60) return `已过 ${mins} 分钟`;
  if (mins < 60 * 24) return `已过 ${Math.floor(mins / 60)} 小时`;
  return `已过 ${Math.floor(mins / 1440)} 天`;
}

function toInputDt(s) {
  // "2026-12-02 09:00:00" → "2026-12-02T09:00"
  return s ? s.slice(0, 16).replace(' ', 'T') : '';
}

function esc(s) {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

// ---------- 图标（线条图标，跟随文字颜色） ----------
const ICONS = {
  mic: '<rect x="9" y="3" width="6" height="11.5" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3"/>',
  sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2.5v2M12 19.5v2M4.6 4.6l1.4 1.4M18 18l1.4 1.4M2.5 12h2M19.5 12h2M4.6 19.4L6 18M18 6l1.4-1.4"/>',
  upcoming: '<path d="M4 6.5h9M4 12h6M4 17.5h9"/><path d="M15.5 8.5L19.5 12l-4 3.5"/>',
  week7: '<rect x="3.5" y="5" width="17" height="15.5" rx="2.5"/><path d="M3.5 9.5h17M8 3v4M16 3v4"/><path d="M7.5 14.5h9M13.5 12l3 2.5-3 2.5"/>',
  calendar: '<rect x="3.5" y="5" width="17" height="15.5" rx="2.5"/><path d="M3.5 9.5h17M8 3v4M16 3v4"/><path d="M8 13.5h.01M12 13.5h.01M16 13.5h.01M8 17h.01M12 17h.01"/>',
  inbox: '<path d="M21 12.5h-5.5l-1.8 2.8h-3.4l-1.8-2.8H3"/><path d="M6.2 5h11.6L21 12.5V18a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-5.5z"/>',
  layers: '<path d="M12 3.5l8.5 4.6L12 12.7 3.5 8.1z"/><path d="M3.5 12.2l8.5 4.6 8.5-4.6"/><path d="M3.5 16.2l8.5 4.6 8.5-4.6"/>',
  checkCircle: '<circle cx="12" cy="12" r="8.5"/><path d="M8.3 12.4l2.5 2.5 5-5.2"/>',
  settings: '<path d="M4 7h9M17 7h3M4 12h3M11 12h9M4 17h11M19 17h1"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="12" r="2"/><circle cx="17" cy="17" r="2"/>',
  search: '<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.2-4.2"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  link: '<path d="M10.5 13.5a3.8 3.8 0 0 0 5.4 0l3-3a3.8 3.8 0 0 0-5.4-5.4l-1.1 1.1"/><path d="M13.5 10.5a3.8 3.8 0 0 0-5.4 0l-3 3a3.8 3.8 0 0 0 5.4 5.4l1.1-1.1"/>',
  pin: '<path d="M12 16.5V21"/><path d="M8.5 3.5h7l-1 5.5 3 3v2.5h-11V12l3-3z"/>',
  clock: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>',
  arrowRight: '<path d="M5 12h13M13 6.5l5.5 5.5-5.5 5.5"/>',
  edit: '<path d="M4.5 19.5h4l10-10-4-4-10 10z"/><path d="M13 7l4 4"/>',
  trash: '<path d="M4.5 7h15M10 11v6M14 11v6M6.5 7l.9 12.2a1.5 1.5 0 0 0 1.5 1.3h6.2a1.5 1.5 0 0 0 1.5-1.3L17.5 7M9.5 7V4.5h5V7"/>',
  check: '<path d="M5.5 12.5l4 4 9-9"/>',
  chevronLeft: '<path d="M14.5 6l-6 6 6 6"/>',
  chevronRight: '<path d="M9.5 6l6 6-6 6"/>',
  bell: '<path d="M6.5 9a5.5 5.5 0 1 1 11 0c0 6 2.5 7.5 2.5 7.5H4s2.5-1.5 2.5-7.5"/><path d="M10 20a2 2 0 0 0 4 0"/>',
  sparkle: '<path d="M12 3.5l1.9 5 5 1.9-5 1.9-1.9 5-1.9-5-5-1.9 5-1.9z"/>',
  up: '<path d="M12 19V5.5M6.5 11L12 5.5 17.5 11"/>',
  down: '<path d="M12 5v13.5M6.5 13l5.5 5.5 5.5-5.5"/>',
  undo: '<path d="M9 14L4.5 9.5 9 5"/><path d="M4.5 9.5h9a5.5 5.5 0 0 1 0 11H11"/>',
  text: '<path d="M5 7h14M5 12h14M5 17h9"/>',
  refresh: '<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"/><path d="M19.5 4.5v4h-4"/>',
  chart: '<path d="M3.5 20.5h17"/><path d="M7 16.5v-5M12 16.5V7M17 16.5v-8"/>',
  flame: '<path d="M12 21a6 6 0 0 0 6-6c0-3.4-2.2-5.5-3.6-8-.5 1.8-1.3 2.9-2.4 3.5.2-2.8-1-5.3-3.5-7 .3 3-1.6 5-3 7.2A6.6 6.6 0 0 0 6 15a6 6 0 0 0 6 6z"/><path d="M12 21a2.5 2.5 0 0 1-2.5-2.5c0-1.6 1.3-2.4 2.5-4 1.2 1.6 2.5 2.4 2.5 4A2.5 2.5 0 0 1 12 21z"/>',
  target: '<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="4.5"/><circle cx="12" cy="12" r=".8" fill="currentColor"/>',
  repeat: '<path d="M17 3.5l3 3-3 3"/><path d="M20 6.5H8.5A4.5 4.5 0 0 0 4 11v1"/><path d="M7 20.5l-3-3 3-3"/><path d="M4 17.5h11.5A4.5 4.5 0 0 0 20 13v-1"/>',
  database: '<ellipse cx="12" cy="6" rx="7.5" ry="3"/><path d="M4.5 6v6c0 1.7 3.4 3 7.5 3s7.5-1.3 7.5-3V6"/><path d="M4.5 12v6c0 1.7 3.4 3 7.5 3s7.5-1.3 7.5-3v-6"/>',
  download: '<path d="M12 4v11M7 10.5l5 5 5-5"/><path d="M4.5 19.5h15"/>',
  folder: '<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>',
  power: '<path d="M12 3.5V12"/><path d="M7 6.5a7 7 0 1 0 10 0"/>',
  moon: '<path d="M19.5 14.5A8 8 0 0 1 9.5 4.5a8 8 0 1 0 10 10z"/>',
  note: '<path d="M6 3.5h8.5L19 8v12.5H6z"/><path d="M14 3.5V8h5M9 12.5h7M9 16h5"/>',
  clip: '<path d="M20 11.5l-7.6 7.6a5 5 0 0 1-7.1-7.1l8.3-8.3a3.3 3.3 0 0 1 4.7 4.7l-8.3 8.3a1.7 1.7 0 0 1-2.4-2.4l7.6-7.6"/>',
  list: '<path d="M9.5 6.5h10M9.5 12h10M9.5 17.5h10"/><path d="M4 6.5l1.2 1.2L7.4 5.5M4 12l1.2 1.2 2.2-2.2"/><circle cx="5.5" cy="17.5" r=".9"/>',
  x: '<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>',
  checkSquare: '<rect x="4" y="4" width="16" height="16" rx="4"/><path d="M8.5 12.2l2.6 2.6 4.6-5.3"/>',
  palette: '<path d="M12 3.5a8.5 8.5 0 1 0 0 17c1.2 0 1.8-.8 1.8-1.7 0-1.2-1-1.6-1-2.7 0-1 .8-1.6 1.8-1.6h2.1a3.8 3.8 0 0 0 3.8-3.8C20.5 6.6 16.7 3.5 12 3.5z"/><circle cx="7.8" cy="11" r="1"/><circle cx="10.5" cy="7.3" r="1"/><circle cx="15" cy="7.6" r="1"/>',
  external: '<path d="M14 4.5h5.5V10"/><path d="M19.5 4.5L11 13"/><path d="M18 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10"/>',
  file: '<path d="M6 3.5h8.5L19 8v12.5H6z"/><path d="M14 3.5V8h5"/>',
  award: '<circle cx="12" cy="9" r="5.5"/><path d="M8.8 13.5L7.5 21l4.5-2.5 4.5 2.5-1.3-7.5"/>',
  palette: '<path d="M12 3.5a8.5 8.5 0 1 0 0 17c1.2 0 1.8-.8 1.8-1.7 0-1.2-1-1.6-1-2.6 0-.9.7-1.6 1.7-1.6h2a4 4 0 0 0 4-4c0-3.9-3.8-7.1-8.5-7.1z"/><circle cx="7.5" cy="11" r=".9"/><circle cx="10" cy="7.3" r=".9"/><circle cx="14.5" cy="7.3" r=".9"/>',
  fold: '<path d="M5.5 12h13"/>',
  reply: '<path d="M9.5 8L5 12.5 9.5 17"/><path d="M5 12.5h9a5 5 0 0 1 5 5V19"/>',
  hourglass: '<path d="M7 3.5h10M7 20.5h10"/><path d="M8 3.5v3.2a4 4 0 0 0 1.6 3.2L12 12l2.4-2.1A4 4 0 0 0 16 6.7V3.5"/><path d="M8 20.5v-3.2a4 4 0 0 1 1.6-3.2L12 12l2.4 2.1a4 4 0 0 1 1.6 3.2v3.2"/>',
};

function icon(name, cls = '') {
  return `<svg class="ic ${cls}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[name] || ''}</svg>`;
}

// 分类颜色：设置里自己挑过的用挑的，没挑的按顺序取
const CAT_COLORS = ['#3b82f6', '#10b981', '#f59e0b', '#8b5cf6', '#ef4444', '#06b6d4', '#ec4899', '#84cc16', '#f97316', '#64748b'];
// 设置里能挑的颜色（分类、优先级底色共用）：克制一点的 12 种
const PICK_COLORS = [
  ['#ef4444', '红'], ['#f97316', '橙'], ['#f59e0b', '琥珀'], ['#eab308', '黄'], ['#84cc16', '青柠'], ['#10b981', '绿'],
  ['#06b6d4', '青'], ['#3b82f6', '蓝'], ['#6366f1', '靛'], ['#8b5cf6', '紫'], ['#ec4899', '粉'], ['#64748b', '石板灰'],
];
let lookSettings = null;
function catColor(i) {
  if (i < 0) return '#9ca3af';
  const s = (typeof state !== 'undefined' && state && state.settings) || lookSettings;
  const own = s && s.cat_colors && s.categories && s.cat_colors[s.categories[i]];
  return own || CAT_COLORS[i % CAT_COLORS.length];
}

function ymd(d) {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

function startOfTomorrow() {
  const n = new Date();
  return new Date(n.getFullYear(), n.getMonth(), n.getDate() + 1);
}

// 新记的待办会放在哪个视图（0.26.0 起没定时间的「待安排」在「未来」的最后）
function targetView(it) {
  if (it.kind === 'none' || !it.due_at) return 'upcoming';
  return parseDt(it.due_at) < startOfTomorrow() ? 'today' : 'upcoming';
}
const VIEW_NAMES = { today: '今天', next7: '未来7天', upcoming: '未来', calendar: '日历', later: '待安排', all: '全部待办', done: '已完成', review: '回顾', plan: '本周计划', report: '日报周报' };
// 提示「已记到哪」：没定时间的说清楚是「未来」里的「待安排」
function targetName(it) {
  return it.kind === 'none' || !it.due_at ? '未来 · 待安排' : VIEW_NAMES[targetView(it)];
}

// 分组标题：今天 / 明天 · 11月30日 周一 / 12月2日 周三
function dayTitle(d) {
  const now = new Date();
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const diff = Math.round((new Date(d.getFullYear(), d.getMonth(), d.getDate()) - today) / 86400000);
  const md = `${d.getFullYear() !== now.getFullYear() ? d.getFullYear() + '年' : ''}${d.getMonth() + 1}月${d.getDate()}日 ${WD[d.getDay()]}`;
  if (diff === 0) return '今天 · ' + md;
  if (diff === 1) return '明天 · ' + md;
  if (diff === 2) return '后天 · ' + md;
  return md;
}

// 输入时预览这句话会排到哪里
function previewText(p) {
  return previewWhen(p) + previewFields(p);
}
function previewWhen(p) {
  if (p.kind === 'none' || !p.due_at) return `${icon('inbox')}<span>放进「未来 · 待安排」，不提醒</span>`;
  const when = `${esc(fmtWhen(p))}${p.kind === 'remind' ? ' 提醒' : ''} · 放进「${VIEW_NAMES[targetView(p)]}」`;
  if (p.repeat) return `${icon('repeat')}<span>${esc(p.repeat)}重复 · 第一次 ${when}</span>`;
  return `${icon('clock')}<span>${when}</span>`;
}
// 0.23.0：认出来的标题、优先级、分类（标题去掉了时间和「提醒我」这些话）
const PV_PRIO = { high: '高', mid: '中', low: '低' };
function previewFields(p) {
  if (!p.title && !p.prio && !p.category) return '';
  let h = '<span class="pv-fields">';
  if (p.title) h += `<span class="pv-t" title="标题">${esc(p.title)}</span>`;
  if (p.prio) h += `<span class="pv-p ${p.prio}">${PV_PRIO[p.prio]}优先级</span>`;
  if (p.category) h += `<span class="pv-c">${esc(p.category)}</span>`;
  return h + '</span>';
}

// 重复规则（daily / weekdays / weekly:3 / monthly:5 / monthly:last / yearly:12-05）的说法
const WD_CN = ['', '一', '二', '三', '四', '五', '六', '日'];
function repeatLabel(r) {
  if (!r) return '';
  const [k, v = ''] = r.split(':');
  if (k === 'daily') return '每天';
  if (k === 'weekdays') return '每个工作日';
  if (k === 'weekly') return `每周${WD_CN[Number(v)] || ''}`;
  if (k === 'monthly') return v === 'last' ? '每月最后一天' : `每月 ${Number(v)} 号`;
  if (k === 'yearly') { const [m, d] = v.split('-').map(Number); return `每年 ${m} 月 ${d} 日`; }
  return '';
}
// 按这一次的日期（YYYY-MM-DD…）算出规则：选「每周」就是每周这一天，选「每月」就是每月这个号
function repeatRule(kind, due) {
  if (!kind || !due) return '';
  const d = parseDt(due.replace('T', ' ').slice(0, 16));
  if (!d) return '';
  if (kind === 'daily' || kind === 'weekdays') return kind;
  if (kind === 'weekly') return `weekly:${d.getDay() || 7}`;
  if (kind === 'monthly') return `monthly:${d.getDate()}`;
  if (kind === 'monthly-last') return 'monthly:last';
  if (kind === 'yearly') return `yearly:${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  return '';
}

// ---------- 外观：浅色 / 深色、主题色（字号由后台按比例缩放整个页面） ----------
// 每种主题色：[浅色下的 主色, 深一点, 浅底, 文字], [深色下的 …]
const ACCENTS = {
  blue: null,
  green: [['#16a34a', '#15803d', '#e8f6ee', '#15803d'], ['#3fbf6f', '#52cc7f', '#1b3326', '#6ad995']],
  purple: [['#7c4dff', '#6a3df0', '#f1edff', '#5b34d6'], ['#a48bff', '#b39dff', '#2c2547', '#bfaeff']],
  orange: [['#ea7a1a', '#d56a0c', '#fdf1e6', '#b85a08'], ['#f59b4c', '#f7aa64', '#3a2a1b', '#f8b77a']],
  pink: [['#e0457b', '#cc3468', '#fdedf3', '#b92c5c'], ['#f07aa2', '#f38db0', '#3d2230', '#f5a3bf']],
  graphite: [['#475569', '#334155', '#eef1f5', '#334155'], ['#94a3b8', '#a8b5c7', '#262b33', '#c0cad8']],
};
const ACCENT_NAMES = [['blue', '蓝'], ['green', '绿'], ['purple', '紫'], ['orange', '橙'], ['pink', '粉'], ['graphite', '石墨']];
let lookNow = { theme: 'system', accent: 'blue' };
const darkMq = window.matchMedia ? window.matchMedia('(prefers-color-scheme: dark)') : null;

function isDark() {
  return lookNow.theme === 'dark' || (lookNow.theme !== 'light' && !!(darkMq && darkMq.matches));
}

function applyLook(s) {
  if (s) { lookNow = { theme: s.theme || 'system', accent: s.accent || 'blue' }; lookSettings = s; }
  const root = document.documentElement;
  // 优先级整行底色：颜色和浓淡放进 CSS 变量，空的是这一级不加底色
  const pc = (lookSettings && lookSettings.prio_colors) || {};
  for (const k of ['high', 'mid', 'low']) {
    if (pc[k]) root.style.setProperty('--prio-' + k, pc[k]);
    else root.style.removeProperty('--prio-' + k);
  }
  root.dataset.prioTint = (lookSettings && lookSettings.prio_tint) || 'm';
  if (lookNow.theme === 'system') delete root.dataset.theme;
  else root.dataset.theme = lookNow.theme;
  root.dataset.accent = lookNow.accent;
  const set = ACCENTS[lookNow.accent];
  for (const k of ['--accent', '--accent-2', '--accent-soft', '--accent-text', '--ring']) root.style.removeProperty(k);
  if (!set) return;
  const [a, a2, soft, text] = set[isDark() ? 1 : 0];
  const rgb = [1, 3, 5].map((i) => parseInt(a.slice(i, i + 2), 16)).join(', ');
  root.style.setProperty('--accent', a);
  root.style.setProperty('--accent-2', a2);
  root.style.setProperty('--accent-soft', soft);
  root.style.setProperty('--accent-text', text);
  root.style.setProperty('--ring', `0 0 0 3px rgba(${rgb}, ${isDark() ? 0.25 : 0.18})`);
}

if (darkMq && darkMq.addEventListener) darkMq.addEventListener('change', () => applyLook());
if (window.__TAURI__) {
  window.__TAURI__.core.invoke('get_settings').then(applyLook).catch(() => {});
  window.__TAURI__.event.listen('settings-changed', () => window.__TAURI__.core.invoke('get_settings').then(applyLook).catch(() => {}));
}

// ---------- 快捷键：按下的键 ↔ 设置里存的写法 ----------
// 存的写法给后台注册用，比如 CommandOrControl+Shift+Space；显示时换成 ⌘⇧Space / Ctrl+Shift+Space
function hotkeyFromEvent(e) {
  const c = e.code || '';
  let key = '';
  if (/^Key[A-Z]$/.test(c)) key = c.slice(3);
  else if (/^Digit[0-9]$/.test(c)) key = c.slice(5);
  else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(c)) key = c;
  else if (c === 'Space') key = 'Space';
  else if (['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Enter', 'Backquote', 'Minus', 'Equal', 'Comma', 'Period', 'Slash', 'Semicolon', 'Quote', 'BracketLeft', 'BracketRight', 'Backslash'].includes(c)) key = c;
  if (!key) return null;
  const mods = [];
  if (IS_MAC ? e.metaKey : e.ctrlKey) mods.push('CommandOrControl');
  if (IS_MAC && e.ctrlKey) mods.push('Control');
  if (!IS_MAC && e.metaKey) mods.push('Super');
  if (e.altKey) mods.push('Alt');
  if (e.shiftKey) mods.push('Shift');
  // 单独一个字母、数字会挡住平时打字：至少要一个 Ctrl / ⌘ / Alt（F1–F24 例外）
  if (!mods.some((m) => m !== 'Shift') && !/^F\d+$/.test(key)) return '';
  return [...mods, key].join('+');
}

function hotkeyLabel(raw) {
  if (!raw) return '';
  const names = { CommandOrControl: IS_MAC ? '⌘' : 'Ctrl', CmdOrCtrl: IS_MAC ? '⌘' : 'Ctrl', Command: '⌘', Cmd: '⌘', Control: IS_MAC ? '⌃' : 'Ctrl', Ctrl: IS_MAC ? '⌃' : 'Ctrl', Alt: IS_MAC ? '⌥' : 'Alt', Option: '⌥', Shift: IS_MAC ? '⇧' : 'Shift', Super: 'Win',
    Space: '空格', ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→', Enter: '回车', Backquote: '`', Minus: '-', Equal: '=', Comma: ',', Period: '.', Slash: '/', Semicolon: ';', Quote: "'", BracketLeft: '[', BracketRight: ']', Backslash: '\\' };
  const parts = raw.split('+').map((p) => names[p] || p);
  return IS_MAC ? parts.join('') : parts.join(' + ');
}
