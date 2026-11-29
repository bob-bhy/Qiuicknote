// ---------- 全局搜索：没完成的、已完成的历史、周计划 ----------
// 用到 main.js 里的 state、invoke、listEl、box、sec、loadDetail、afterRender 等

const SEARCH_SCOPES = [['all', '全部'], ['open', '没完成'], ['done', '已完成'], ['plans', '周计划']];

function weekLabel(week) {
  const d = parseDt(week + ' 00:00:00');
  const e = new Date(d.getTime() + 6 * 86400e3);
  const now = new Date();
  const mon = new Date(now.getFullYear(), now.getMonth(), now.getDate() - ((now.getDay() + 6) % 7));
  const diff = Math.round((d - mon) / (7 * 86400e3));
  const name = diff === 0 ? '本周' : diff === -1 ? '上周' : diff === 1 ? '下周' : '';
  const range = d.getMonth() === e.getMonth() ? `${d.getMonth() + 1}月${d.getDate()}日–${e.getDate()}日` : `${d.getMonth() + 1}月${d.getDate()}日–${e.getMonth() + 1}月${e.getDate()}日`;
  return (d.getFullYear() !== now.getFullYear() ? `${d.getFullYear()}年 ` : '') + (name ? `${name} · ${range}` : range);
}

async function renderSearch() {
  const q = state.query;
  const tok = renderSeq;
  const r = await invoke('search_all', { q });
  if (q !== state.query || tok !== renderSeq) return;
  state.searchData = r;
  const scope = state.searchScope || 'all';
  const n = { all: r.open.length + r.done.length + r.plans.length, open: r.open.length, done: r.done.length, plans: r.plans.length };
  await loadDetail([...r.open, ...r.done]);
  if (tok !== renderSeq) return;
  let h = `<div class="search-bar">${SEARCH_SCOPES.map(([k, label]) =>
    `<button class="chip-btn ${scope === k ? 'on' : ''}" data-act="s-scope" data-scope="${k}" ${n[k] || k === 'all' ? '' : 'disabled'}>${label}<b>${n[k]}</b></button>`).join('')}
    <span class="hint">${r.words.length > 1 ? '几个词都要出现' : '空格分开可以同时找几个词'}，标题、备注、子任务、附件名、周计划都会找</span></div>`;
  if (!n.all) {
    h += `<div class="empty">${icon('search')}<p>没找到「${esc(q)}」</p><p class="muted small">换个说法试试，或者少输一个词</p></div>`;
    listEl.innerHTML = h;
    return;
  }
  const show = (k) => scope === 'all' || scope === k;
  if (show('open') && r.open.length) h += sec('没完成', r.open.length) + box(r.open);
  if (show('done') && r.done.length) {
    const more = scope === 'done' || state.searchMore;
    const list = more ? r.done : r.done.slice(0, 8);
    h += sec('已完成', r.done.length) + box(list);
    if (list.length < r.done.length) h += `<button class="btn sm ghost more-btn" data-act="s-more">再看 ${r.done.length - list.length} 条已完成的</button>`;
  }
  if (show('plans') && r.plans.length) {
    h += sec('周计划', r.plans.length);
    const weeks = [];
    for (const p of r.plans) {
      let w = weeks.find((x) => x.week === p.week);
      if (!w) weeks.push((w = { week: p.week, lines: [] }));
      w.lines.push(p);
    }
    h += '<div class="box s-plans">' + weeks.map((w) => `<div class="s-week"><button class="s-wk" data-act="s-week" data-week="${w.week}" title="打开那一周的计划">${icon('target')}${weekLabel(w.week)}${icon('chevronRight')}</button>
      ${w.lines.map((l) => `<div class="s-pl ${l.done ? 'done' : ''}" data-act="s-week" data-week="${w.week}" data-line="${l.id}"><span class="s-sec">${esc(l.section)}</span><span class="s-tx">${esc(l.text)}</span>${l.done ? `<span class="s-st">${icon('check')}已划掉</span>` : ''}</div>`).join('')}</div>`).join('') + '</div>';
  }
  listEl.innerHTML = h;
  markWords(listEl, r.words);
  afterRender();
}

// 把找到的词标出来（只改文字，不动按钮和输入框）
function markWords(root, words) {
  const ws = words.filter(Boolean).map((w) => w.toLowerCase());
  if (!ws.length) return;
  const targets = root.querySelectorAll('.item .title, .item .found span, .s-tx, .s-sec');
  for (const el of targets) {
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    const nodes = [];
    while (walker.nextNode()) nodes.push(walker.currentNode);
    for (const node of nodes) {
      const text = node.nodeValue;
      const low = text.toLowerCase();
      const marks = [];
      for (const w of ws) {
        let i = low.indexOf(w);
        while (i >= 0) { marks.push([i, i + w.length]); i = low.indexOf(w, i + w.length); }
      }
      if (!marks.length) continue;
      marks.sort((a, b) => a[0] - b[0]);
      const frag = document.createDocumentFragment();
      let at = 0;
      for (const [s, e] of marks) {
        if (s < at) continue;
        if (s > at) frag.appendChild(document.createTextNode(text.slice(at, s)));
        const m = document.createElement('mark');
        m.textContent = text.slice(s, e);
        frag.appendChild(m);
        at = e;
      }
      if (at < text.length) frag.appendChild(document.createTextNode(text.slice(at)));
      node.parentNode.replaceChild(frag, node);
    }
  }
}

async function searchAction(act, btn) {
  switch (act) {
    case 's-scope':
      state.searchScope = btn.dataset.scope;
      return renderList();
    case 's-more':
      state.searchMore = true;
      return renderList();
    case 's-week': {
      state.query = '';
      $('search').value = '';
      state.view = 'plan';
      state.category = '';
      state.planWeek = btn.dataset.week;
      state.planFlash = btn.dataset.line ? Number(btn.dataset.line) : null;
      await refresh();
      if (state.planFlash) {
        const el = listEl.querySelector(`.pl[data-id="${state.planFlash}"]`);
        if (el) {
          el.scrollIntoView({ block: 'center', behavior: 'smooth' });
          el.classList.add('flash');
          setTimeout(() => el.classList.remove('flash'), 2000);
        }
        state.planFlash = null;
      }
      return;
    }
  }
}
