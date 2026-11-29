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
  if (item.kind === 'none' || !item.due_at) return '稍后处理，不提醒';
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
