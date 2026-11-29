const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const list = document.getElementById('list');
let collapsed = false;

function beep() {
  try {
    const c = new AudioContext();
    const o = c.createOscillator();
    const g = c.createGain();
    o.frequency.value = 880;
    g.gain.value = 0.06;
    o.connect(g);
    g.connect(c.destination);
    o.start();
    setTimeout(() => { o.stop(); c.close(); }, 200);
  } catch (e) { /* 没有声音也没关系 */ }
}

async function refresh() {
  const items = await invoke('alerting_items');
  if (!items.length) {
    collapsed = false;
    await invoke('hide_window', { label: 'reminder' });
    return;
  }
  if (collapsed) return;
  document.getElementById('count').textContent = `${items.length} 件事到时间了`;
  list.innerHTML = items.map((it) => {
    const od = isOverdue(it);
    return `<div class="rem" data-id="${it.id}">
      <div class="t">${esc(it.title)}</div>
      <div class="w ${od ? 'overdue' : ''}">${icon('clock')}${esc(fmtWhen(it))}${od ? ' · ' + overdueText(it) : ''}</div>
      <div class="b">
        <button class="btn sm primary" data-act="done">${icon('check')}完成</button>
        <button class="btn sm" data-act="hour">1 小时后</button>
        <button class="btn sm" data-act="tomorrow">明天</button>
      </div>
    </div>`;
  }).join('');
  // 隐藏的窗口里量不准高度，按条数估算（标题超过一行的多留一行）
  const h = 52 + items.reduce((sum, it) => sum + (it.title.length > 18 ? 122 : 100), 0);
  invoke('fit_reminder', { height: h });
}

list.addEventListener('click', async (e) => {
  const btn = e.target.closest('button[data-act]');
  if (!btn) return;
  const id = Number(btn.closest('.rem').dataset.id);
  const act = btn.dataset.act;
  if (act === 'done') await invoke('complete_item', { id });
  else await invoke('snooze_item', { id, mode: act });
  // 列表刷新由 items-changed 事件触发
});

document.getElementById('collapse').addEventListener('click', () => {
  collapsed = true;
  invoke('hide_window', { label: 'reminder' });
});

// 新的一轮提醒到点：即使之前收起了，也重新弹出来
listen('reminder-open', () => { collapsed = false; beep(); refresh(); });
listen('items-changed', refresh);
setInterval(refresh, 60000);
refresh();
