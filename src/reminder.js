const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const list = document.getElementById('list');
let collapsed = false;
// 点了「更多」、展开了稍后提醒选项的那几条
const moreOpen = new Set();

// 「稍后再说」的更多选项：返回 [显示的字, mode]
function snoozeChoices() {
  const n = new Date();
  const at = (days, h, m = 0) => {
    const d = new Date(n.getFullYear(), n.getMonth(), n.getDate() + days, h, m);
    return `at:${ymd(d)} ${pad(h)}:${pad(m)}`;
  };
  const list = [['10 分钟后', 'min:10'], ['30 分钟后', 'min:30'], ['3 小时后', 'min:180']];
  const h = n.getHours();
  if (h < 13) list.push(['今天下午 2 点', at(0, 14)]);
  else if (h < 17) list.push(['今天傍晚 6 点', at(0, 18)]);
  list.push(['明天下午 2 点', at(1, 14)]);
  const toMon = (8 - n.getDay()) % 7 || 7;
  list.push(['下周一上午', at(toMon, 9)]);
  return list;
}

function moreBox(id) {
  const n = new Date(Date.now() + 2 * 3600e3);
  const def = `${ymd(n)}T${pad(n.getHours())}:00`;
  return `<div class="snooze-more">
    ${snoozeChoices().map(([l, m]) => `<button class="mini" data-snooze="${m}">${l}</button>`).join('')}
    <div class="snooze-custom"><input type="datetime-local" value="${def}" /><button class="mini primary" data-snooze="custom">到时再提醒</button></div>
  </div>`;
}

function hintCard() {
  const where = IS_MAC ? '屏幕顶上菜单栏里' : '任务栏右下角托盘里';
  return `<div class="rem plan" data-hint="1">
    <div class="t">随手记还在后台运行</div>
    <div class="w">${icon('moon')}关掉窗口不会退出，到点照样提醒</div>
    <div class="bt">要打开时点${where}的图标，或者按快捷键记一条。${IS_MAC ? '' : '看不到图标的话，点托盘旁边的 ^ 把它拖出来。'}</div>
    <div class="b"><button class="btn sm primary" data-hint="ok">知道了</button></div>
  </div>`;
}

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

// 周一「定本周计划」、周五「回顾这一周」
function promptCard(p) {
  if (p.kind === 'start') {
    const sub = p.carried ? `上周还有 ${p.carried} 项没做完，已经带到本周` : p.total ? `已经写了 ${p.total} 项，再看一眼` : '花两分钟列一下这周的重点';
    return `<div class="rem plan" data-kind="start">
      <div class="t">新的一周，定一下本周计划</div>
      <div class="w">${icon('target')}${esc(sub)}</div>
      <div class="b"><button class="btn sm primary" data-pact="open">${icon('target')}打开周计划</button><button class="btn sm" data-pact="hour">1 小时后</button></div>
    </div>`;
  }
  const left = p.total - p.done;
  return `<div class="rem plan" data-kind="end">
    <div class="t">这周快结束了，回顾一下</div>
    <div class="w">${icon('checkCircle')}本周计划完成了 ${p.done} / ${p.total} 项${left ? `，还有 ${left} 项` : ''}</div>
    <div class="b"><button class="btn sm primary" data-pact="open">看看</button><button class="btn sm" data-pact="ok">知道了</button></div>
  </div>`;
}

function greet() {
  const h = new Date().getHours();
  return h < 12 ? '早上好' : h < 18 ? '下午好' : '晚上好';
}

// 每天早上（默认 10:00）的今日简报和 AI 洞察
const PRIO_CN = { high: '高', mid: '中', low: '低' };
function adviseSecs(b) {
  let h = '';
  if (b.high && b.high.length) {
    h += `<div class="adv-sec"><div class="adv-st">${icon('flame')}今天优先级高的 ${b.high_n} 件</div>
      ${b.high.map(([, t, w]) => `<div class="adv-li"><span class="prio p-high">高</span><span>${esc(t)}<span class="w"> · ${esc(w)}</span></span></div>`).join('')}</div>`;
  }
  if (b.overload) {
    const o = b.overload;
    h += `<div class="adv-sec"><div class="adv-st">${icon('calendar')}${esc(o.label)}排了 ${o.count} 件，有点满</div>
      <div class="adv-li">建议把 ${o.moves.map((m) => `「${esc(m.title)}」`).slice(0, 3).join('')}${o.moves.length > 3 ? ` 等 ${o.moves.length} 件` : ''}挪到空一点的日子</div>
      <div class="adv-b"><button class="btn sm" data-bact="overload:${esc(o.day)}">照建议挪</button><button class="btn sm ghost" data-bact="view:next7">去看看</button></div></div>`;
  }
  if (b.sugg) {
    h += `<div class="adv-sec"><div class="adv-st">${icon('inbox')}待安排里 ${b.sugg} 条，帮你想好了放哪天</div>
      <div class="adv-b"><button class="btn sm" data-bact="view:upcoming">去看看</button></div></div>`;
  }
  if (b.week && b.week.length) {
    h += `<div class="adv-sec"><div class="adv-st">${icon('sparkle')}本周洞察</div>
      ${b.week.map((l) => `<div class="adv-li">· ${esc(l)}</div>`).join('')}
      <div class="adv-b"><button class="btn sm ghost" data-bact="view:review">看回顾</button></div></div>`;
  }
  return h;
}
function adviseHeight(b) {
  const lines = (t) => Math.ceil(t.length / 24);
  let h = 0;
  if (b.high && b.high.length) h += 34 + b.high.reduce((n, [, t, w]) => n + lines(t + w + ' · ') * 19 + 4, 0);
  if (b.overload) h += 34 + 19 * 2 + 40;
  if (b.sugg) h += 34 + 40;
  if (b.week && b.week.length) h += 34 + b.week.reduce((n, l) => n + lines(l) * 19 + 4, 0) + 40;
  return h;
}
function briefCard(b) {
  return `<div class="rem plan rem-brief">
    <div class="t">${icon('sparkle')}今日简报</div>
    <div class="bt">${esc(b.text)}</div>
    ${adviseSecs(b)}
    <div class="b" style="margin-top:10px"><button class="btn sm primary" data-bact="open">打开今天</button><button class="btn sm" data-bact="ok">知道了</button></div>
  </div>`;
}

// ---------- 下班收尾 ----------
// 点了「不做了」的：先划掉，4 秒内能撤销，过了才真的删
const dropping = new Map();
let wrapDoneTimer = null;

function wrapupCard(w) {
  const rows = w.items.map((it) => {
    const od = isOverdue(it);
    if (dropping.has(it.id)) {
      return `<div class="wu-row dropped" data-id="${it.id}"><span class="wu-t"><s>${esc(it.title)}</s></span><span class="wu-st">不做了</span><button class="mini" data-wu="undrop">撤销</button></div>`;
    }
    return `<div class="wu-row" data-id="${it.id}">
      <button class="check" data-wu="done" title="其实做完了">${icon('check')}</button>
      <div class="wu-body"><div class="wu-t">${esc(it.title)}</div><div class="wu-w ${od ? 'od' : ''}">${od ? overdueText(it) : esc(fmtWhen(it))}</div></div>
      <div class="wu-acts"><button class="mini" data-wu="tomorrow" title="改到明天，时间不变">明天</button><button class="mini" data-wu="week" title="改到${esc(w.week_label)}，时间不变">${esc(w.week_label)}</button><button class="mini ghost" data-wu="drop" title="删掉这一条">不做了</button></div>
    </div>`;
  }).join('');
  // 周五：本周计划的回顾也在这里，不另外弹
  const [pd, pt] = w.plan || [0, 0];
  const plan = w.plan ? `<div class="wu-plan">${icon('target')}<span class="grow">本周计划完成了 ${pd} / ${pt} 项${pt > pd ? `，还有 ${pt - pd} 项` : ''}</span><button class="mini" data-wu="plan">看看</button></div>` : '';
  if (!w.items.length) {
    return `<div class="rem plan wu wu-all" data-wrap="1">
      <div class="t">${icon('award')}收尾完成</div>
      <div class="bt">${w.done_today ? `今天做完了 ${w.done_today} 件，` : ''}剩下的都安排好了。${new Date().getDay() === 5 ? '周末愉快。' : '下班吧，明天见。'}</div>
      ${plan}
      <div class="b"><button class="btn sm primary" data-wu="close">下班</button></div>
    </div>`;
  }
  return `<div class="rem plan wu" data-wrap="1">
    <div class="t">${icon('moon')}下班前收个尾</div>
    <div class="w">${w.done_today ? `今天做完了 ${w.done_today} 件，` : ''}还有 ${w.items.length} 件没做完，一条条安排一下</div>
    ${plan}
    <div class="wu-list">${rows}</div>
    <div class="b"><button class="btn sm primary" data-wu="all-tomorrow">剩下的都推到明天</button><button class="btn sm" data-wu="close">先这样</button></div>
  </div>`;
}

function wrapupHeight(w) {
  const p = w.plan ? 40 : 0;
  if (!w.items.length) return 120 + p;
  return 128 + p + w.items.reduce((sum, it) => sum + (it.title.length > 14 ? 66 : 50), 0);
}

// 把还没删的「不做了」都删掉
async function flushDrops() {
  const ids = [...dropping.keys()];
  for (const id of ids) {
    clearTimeout(dropping.get(id));
    dropping.delete(id);
    await invoke('delete_item', { id }).catch(() => {});
  }
}

async function wrapAction(act, btn) {
  const row = btn.closest('.wu-row');
  const id = row ? Number(row.dataset.id) : null;
  if (act === 'plan') {
    await invoke('plan_prompt_act', { kind: 'end', act: 'open' });
  } else if (act === 'done') {
    row.classList.add('rem-done');
    await sleep(240);
    await invoke('complete_item', { id });
  } else if (act === 'tomorrow' || act === 'week') {
    row.classList.add('wu-away');
    await sleep(220);
    const to = act === 'tomorrow' ? 'tomorrow' : 'date:' + lastWrap.week_date;
    await invoke('move_item', { id, to });
  } else if (act === 'drop') {
    dropping.set(id, setTimeout(async () => {
      dropping.delete(id);
      await invoke('delete_item', { id }).catch(() => {});
    }, 4000));
    refresh();
  } else if (act === 'undrop') {
    clearTimeout(dropping.get(id));
    dropping.delete(id);
    refresh();
  } else if (act === 'all-tomorrow' || act === 'close') {
    await flushDrops();
    await invoke('wrapup_act', { act: act === 'all-tomorrow' ? 'tomorrow' : 'close' });
  }
}
let lastWrap = null;

async function refresh() {
  // 正在选「到时再提醒」的时间：先不重画，免得选了一半被冲掉
  const ae = document.activeElement;
  if (ae && ae.matches && ae.matches('.snooze-custom input') && !collapsed) return;
  const [items, prompts, brief, hint, wrap] = await Promise.all([invoke('alerting_items'), invoke('plan_prompts'), invoke('brief_alert'), invoke('tray_hint'), invoke('wrapup_alert')]);
  lastWrap = wrap;
  // 全部安排好了：「收尾完成」停几秒自己收起
  clearTimeout(wrapDoneTimer);
  if (wrap && !wrap.items.length && !wrap.plan) wrapDoneTimer = setTimeout(() => invoke('wrapup_act', { act: 'close' }), 6000);
  if (!items.length && !prompts.length && !brief && !hint && !wrap) {
    collapsed = false;
    await invoke('hide_window', { label: 'reminder' });
    return;
  }
  if (collapsed) return;
  document.getElementById('count').textContent = items.length ? `${items.length} 件事到时间了` : wrap ? '下班收尾' : brief ? greet() : prompts.length ? '周计划' : '随手记';
  for (const id of [...moreOpen]) if (!items.some((it) => it.id === id)) moreOpen.delete(id);
  list.innerHTML = (hint ? hintCard() : '') + (wrap ? wrapupCard(wrap) : '') + (brief ? briefCard(brief) : '') + prompts.map(promptCard).join('') + items.map((it) => {
    const od = isOverdue(it);
    return `<div class="rem" data-id="${it.id}">
      <div class="t">${esc(it.title)}</div>
      <div class="w ${od ? 'overdue' : ''}">${icon('clock')}${esc(fmtWhen(it))}${od ? ' · ' + overdueText(it) : ''}${it.repeat ? ` · ${icon('repeat')}${esc(repeatLabel(it.repeat))}` : ''}</div>
      <div class="b">
        <button class="btn sm primary" data-act="done">${icon('check')}完成</button>
        <button class="btn sm" data-act="hour">1 小时后</button>
        <button class="btn sm" data-act="tomorrow" title="推到明天，明天上午 9 点提醒">明天上午</button>
        <button class="btn sm ghost ${moreOpen.has(it.id) ? 'on' : ''}" data-act="more" title="更多稍后提醒的时间">更多</button>
      </div>
      ${moreOpen.has(it.id) ? moreBox(it.id) : ''}
    </div>`;
  }).join('');
  // 隐藏的窗口里量不准高度，按条数估算（标题超过一行的多留一行）
  const h = 52 + (hint ? 150 : 0) + (wrap ? wrapupHeight(wrap) : 0) + (brief ? 96 + Math.ceil(brief.text.length / 22) * 20 + adviseHeight(brief) : 0) + prompts.length * 100 +
    items.reduce((sum, it) => sum + (it.title.length > 18 ? 122 : 100) + (moreOpen.has(it.id) ? 132 : 0), 0);
  invoke('fit_reminder', { height: h });
}

list.addEventListener('click', async (e) => {
  const wb = e.target.closest('[data-wu]');
  if (wb) return wrapAction(wb.dataset.wu, wb);
  const bb = e.target.closest('button[data-bact]');
  if (bb) {
    await invoke('brief_act', { act: bb.dataset.bact });
    return;
  }
  const pb = e.target.closest('button[data-pact]');
  if (pb) {
    await invoke('plan_prompt_act', { kind: pb.closest('.rem').dataset.kind, act: pb.dataset.pact });
    return;
  }
  if (e.target.closest('button[data-hint]')) {
    await invoke('tray_hint_ok');
    return;
  }
  const sb = e.target.closest('button[data-snooze]');
  if (sb) {
    const id = Number(sb.closest('.rem').dataset.id);
    let mode = sb.dataset.snooze;
    if (mode === 'custom') {
      const v = sb.parentElement.querySelector('input').value;
      if (!v) return;
      mode = 'at:' + v.replace('T', ' ');
    }
    // 选了过去的时间：先说，别让卡片飞走
    if (mode.startsWith('at:') && parseDt(mode.slice(3)) <= new Date()) {
      sb.textContent = '要选以后的时间';
      setTimeout(() => { sb.textContent = '到时再提醒'; }, 2000);
      return;
    }
    if (document.activeElement) document.activeElement.blur();
    await awayToTray(sb.closest('.rem'));
    try {
      await invoke('snooze_item', { id, mode });
      moreOpen.delete(id);
    } catch (err) {
      // 没推成：卡片放回来
      await refresh();
    }
    return;
  }
  const btn = e.target.closest('button[data-act]');
  if (!btn) return;
  const id = Number(btn.closest('.rem').dataset.id);
  const act = btn.dataset.act;
  if (act === 'more') {
    moreOpen.has(id) ? moreOpen.delete(id) : moreOpen.add(id);
    refresh();
    return;
  }
  const card = btn.closest('.rem');
  if (act === 'done') {
    card.classList.add('rem-done');
    await sleep(260);
    await invoke('complete_item', { id });
  } else {
    await awayToTray(card);
    await invoke('snooze_item', { id, mode: act });
  }
  // 列表刷新由 items-changed 事件触发
});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// 稍后再说：这张卡片缩小、往右下角（托盘那边）飞走
function awayToTray(card) {
  if (!card || (window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches)) return Promise.resolve();
  const a = card.animate(
    [
      { transform: 'none', opacity: 1 },
      { transform: 'translate(60px, 40px) scale(.35)', opacity: 0 },
    ],
    { duration: 300, easing: 'cubic-bezier(.5,0,.75,0)', fill: 'forwards' },
  );
  return new Promise((r) => { a.onfinish = r; setTimeout(r, 400); });
}

document.getElementById('collapse').addEventListener('click', () => {
  flushDrops();
  collapsed = true;
  invoke('hide_window', { label: 'reminder' });
});

// 新的一轮提醒到点：即使之前收起了，也重新弹出来
// 弹出来时从右边滑进来
function slideIn() {
  const box = document.getElementById('wrap');
  if (!box || (window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches)) return;
  box.animate([{ transform: 'translateX(28px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 320, easing: 'cubic-bezier(.2,.8,.2,1)' });
}
listen('reminder-open', () => { collapsed = false; beep(); refresh().then(slideIn); });
listen('items-changed', refresh);
setInterval(refresh, 60000);
refresh();

// 自检：主窗口发来要做的动作，在这个窗口里真的点收尾卡片上的按钮，再把结果发回去
listen('reminder-selftest', async (e) => {
  const { emit } = window.__TAURI__.event;
  const out = { ok: true, log: [] };
  const rowOf = (txt) => [...list.querySelectorAll('.wu-row')].find((r) => r.textContent.includes(txt));
  try {
    collapsed = false;
    await refresh();
    for (const [txt, act] of e.payload.steps) {
      let row = null;
      for (let i = 0; i < 15 && !(row = rowOf(txt)); i++) await sleep(200);
      if (!row) throw new Error('收尾卡片里没有「' + txt + '」：' + list.textContent.slice(0, 80));
      row.querySelector(`[data-wu="${act}"]`).click();
      await sleep(700);
      out.log.push(txt + '→' + act);
    }
    if (e.payload.close) {
      const b = list.querySelector('[data-wu="close"]');
      if (!b) throw new Error('没有收起的按钮');
      out.log.push('卡片：' + list.querySelector('.wu .t').textContent);
      b.click();
      await sleep(600);
    }
    if (window.__qnErrors.length) throw new Error('提醒窗口出错：' + window.__qnErrors.join(' | '));
  } catch (err) {
    out.ok = false;
    out.log.push(String(err));
  }
  emit('reminder-selftest-result', out);
});

// 不弹浏览器的右键菜单（输入框里保留剪切、复制、粘贴）
document.addEventListener('contextmenu', (e) => { if (!(e.target.closest && e.target.closest('input, textarea'))) e.preventDefault(); });
