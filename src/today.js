// ---------- 0.24.0：「今天」改成工作指挥中心 ----------
// 打开电脑先看这一页：上面四个数（必须做 / 要跟进 / 等回复到期 / 已完成，点一下只看那一组），
// 然后是「今天最重要的 3 件事」，下面按「必须做」「要跟进」「等回复到期」分好组。
// 用到 main.js 里的 state、invoke、box、sec、row、esc、icon、ymd 等

// 像是跟进类的事（跟进、催、问一下、确认……）
const FOLLOW_RE = /跟进|跟催|催一?下|催促|催款|催货|回复|回访|问一下|问问|问下|确认|联系|沟通|追一下|follow/i;

// 今天的一条属于哪一组：wait 等回复到期 / follow 要跟进 / must 必须做
function todayKind(it) {
  if (it.wait_on) return 'wait';
  if (it.follow_count > 0 || FOLLOW_RE.test(it.title) || (it.category && it.category.includes('跟进'))) return 'follow';
  return 'must';
}

const TODAY_GROUPS = [
  ['must', '必须做', '今天到期的、已经过期的，今天得做完'],
  ['follow', '要跟进', '跟进过、说好今天再看的；要问一下、确认一下的'],
  ['wait', '等回复到期', '在等的回复到了说好的日子，去问问'],
  ['done', '已完成', '今天做完的事'],
];

// 一组里：置顶的、过期的在前，然后按时间
function todaySort(list) {
  const today = ymd(new Date());
  const rank = (it) => (it.pinned ? 0 : it.due_at && it.due_at.slice(0, 10) < today ? 1 : 2);
  return list.slice().sort((a, b) => rank(a) - rank(b) || (a.due_at || '9999').localeCompare(b.due_at || '9999'));
}

function todayTiles(items) {
  const today = ymd(new Date());
  const n = { must: 0, follow: 0, wait: 0, done: state.counts ? state.counts.done_today : 0 };
  let overdue = 0;
  for (const it of items) {
    const k = todayKind(it);
    n[k]++;
    if (k === 'must' && it.kind !== 'none' && it.due_at && it.due_at.slice(0, 10) < today) overdue++;
  }
  const sub = {
    must: overdue ? `其中 ${overdue} 件过期` : n.must ? '今天要做完' : '没有了',
    follow: n.follow ? '跟进一下就行' : '没有了',
    wait: n.wait ? '去问问' : '没有到期的',
    done: n.done ? (items.length ? `还剩 ${items.length} 件` : '全部做完') : '做完一件打个勾',
  };
  const tiles = TODAY_GROUPS.map(([k, label, tip]) => {
    const on = state.todayGroup === k;
    const warn = k === 'must' && overdue;
    return `<button class="t-tile t-${k} ${on ? 'on' : ''} ${n[k] ? '' : 'zero'}" data-act="tgroup" data-g="${k}" title="${on ? '点一下显示全部' : esc(tip) + '。点一下只看这一组'}">
      <span class="tl">${label}</span><span class="tv">${n[k]}</span><span class="ts ${warn ? 'red' : ''}">${esc(sub[k])}</span></button>`;
  }).join('');
  return `<div class="t-tiles">${tiles}</div>`;
}

// 下面的列表：按组分好；点了上面某个数就只看那一组
async function todayList(items) {
  const g = state.todayGroup;
  if (g === 'done') {
    const today = ymd(new Date());
    const done = (await invoke('list_items', { view: 'done', category: null, query: null })).filter((i) => i.done_at && i.done_at.slice(0, 10) === today);
    if (!done.length) return `<div class="empty small">${icon('checkCircle')}<div class="t1">今天还没有做完的事</div><div><a data-act="tgroup" data-g="">显示全部</a></div></div>`;
    return sec('今天做完的', done.length) + box(done);
  }
  const groups = { must: [], follow: [], wait: [] };
  for (const it of items) groups[todayKind(it)].push(it);
  if (g && !groups[g].length) {
    const name = TODAY_GROUPS.find((x) => x[0] === g)[1];
    return `<div class="empty small">${icon('checkCircle')}<div class="t1">「${name}」里没有事了</div><div><a data-act="tgroup" data-g="">显示全部</a></div></div>`;
  }
  let h = '';
  for (const [k, label] of TODAY_GROUPS) {
    if (k === 'done' || !groups[k].length || (g && g !== k)) continue;
    h += sec(label, groups[k].length, k === 'wait' ? 'warn' : '') + box(todaySort(groups[k]));
  }
  return h;
}

// 「今天最重要的 3 件事」里，聚焦那件下面的另外两件
function topMore(list) {
  if (!list || !list.length) return '';
  return `<div class="top-more">${list.map((c, i) => `<div class="top-row" data-id="${c.item_id}">
      <span class="top-n">${i + 2}</span>
      <button class="top-check" data-act="top-done" title="做完了">${icon('check')}</button>
      <div class="grow"><div class="top-t" data-act="top-open" title="在列表里找到这一条">${esc(c.title)}</div>${c.why ? `<div class="top-w">${esc(c.why)}</div>` : ''}</div>
    </div>`).join('')}</div>`;
}

async function topAction(act, btn) {
  const rowEl = btn.closest('.top-row');
  const id = Number(rowEl.dataset.id);
  if (act === 'top-open') {
    const el = listEl.querySelector(`.box .item[data-id="${id}"]`);
    if (el) {
      el.scrollIntoView({ block: 'center', behavior: 'smooth' });
      el.classList.add('flash');
      setTimeout(() => el.classList.remove('flash'), 1800);
    }
    return;
  }
  if (act === 'top-done') {
    rowEl.classList.add('completing');
    await new Promise((r) => setTimeout(r, 320));
    const next = await invoke('complete_item', { id });
    toast(next ? `完成了 · 下一次 ${fmtWhen(next)}` : '做完了一件重要的事', false, {
      icon: 'award',
      action: { label: '撤销', fn: async () => { await invoke('reopen_item', { id }); } },
    });
  }
}
