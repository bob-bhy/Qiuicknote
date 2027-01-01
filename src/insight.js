// ---------- AI 洞察：今日聚焦、周 / 月回顾 ----------
// 用到 main.js 里的 state、invoke、listEl、toast、renderList、revealItem 等

// 「今天」页最上面：今天最该先做的一件
async function focusCard() {
  let r;
  try { r = await invoke('focus_get'); } catch (e) { return ''; }
  state.focus = r;
  const f = r.focus;
  const tag = r.making ? '<span class="fc-sub">AI 正在帮你挑…</span>' : f.ai ? '<span class="fc-sub">AI 挑的</span>' : '';
  const finished = f.finished.length;
  if (!f.key) {
    return `<div class="focus empty"><div class="fc-h">${icon('target')}<b>今日聚焦</b>${tag}<span class="sp"></span>
      ${f.skipped.length ? `<button class="btn sm ghost" data-act="focus-reset">重新挑</button>` : ''}</div>
      <p class="fc-why">${finished ? `今天已经做完 ${finished} 件最重要的事了。` : ''}没有特别急的事。可以翻翻「待安排」，或者联系一个好久没联系的客户。</p></div>`;
  }
  if (r.done) {
    return `<div class="focus done"><div class="fc-h">${icon('award')}<b>今天最重要的一件做完了</b><span class="sp"></span>
      <button class="btn sm" data-act="focus-next">再挑一件</button></div>
      <div class="fc-t"><s>${esc(f.title)}</s></div>
      <p class="fc-why">${(r.more || []).length ? '接下来可以做这几件' : `剩下的事都没那么急了${finished ? `，今天已经做完 ${finished + 1} 件重点` : ''}。`}</p>${topMore(r.more)}</div>`;
  }
  const isCode = !f.item_id;
  const n = 1 + (r.more || []).length;
  return `<div class="focus" data-id="${f.item_id || ''}"><div class="fc-h">${icon('target')}<b>${n > 1 ? `今天最重要的 ${n} 件事` : '今日聚焦'}</b>${tag}<span class="sp"></span>
      <button class="icon-btn xs" data-act="focus-skip" title="第一件今天不做，换一件">${icon('refresh')}</button></div>
    <div class="fc-row">${n > 1 ? '<span class="top-n">1</span>' : ''}
      <button class="fc-check" data-act="${isCode ? 'focus-follow' : 'focus-done'}" title="${isCode ? '记一条今天跟进' : '做完了'}">${icon(isCode ? 'plus' : 'check')}</button>
      <div class="grow"><div class="fc-t" data-act="focus-open" title="${isCode ? '' : '在列表里找到这一条'}">${esc(f.title)}</div>
        <p class="fc-why">${esc(f.why)}</p></div>
      ${isCode ? '<button class="btn sm" data-act="focus-follow">今天跟进</button>' : ''}
    </div>
    ${topMore(r.more)}
  </div>`;
}

// 在别处打勾完成了聚焦的那件，也庆祝一下
function isFocusItem(id) {
  return state.focus && state.focus.focus && state.focus.focus.item_id === id && !state.focus.done;
}

async function focusAction(act, btn) {
  const f = state.focus && state.focus.focus;
  switch (act) {
    case 'focus-open': {
      if (!f || !f.item_id) return;
      const el = listEl.querySelector(`.list-today .item[data-id="${f.item_id}"], .item[data-id="${f.item_id}"]`);
      if (el && !el.closest('.focus')) {
        el.scrollIntoView({ block: 'center', behavior: 'smooth' });
        el.classList.add('flash');
        setTimeout(() => el.classList.remove('flash'), 1800);
        return;
      }
      const it = (await invoke('list_items', { view: 'all', category: null, query: null })).find((i) => i.id === f.item_id);
      if (it) return revealItem(it);
      return;
    }
    case 'focus-done': {
      if (!f || !f.item_id) return;
      const card = btn.closest('.focus');
      card.classList.add('completing');
      await new Promise((r) => setTimeout(r, 380));
      const id = f.item_id;
      const next = await invoke('complete_item', { id });
      toast(next ? `做完了最重要的一件 · 下一次 ${fmtWhen(next)}` : '做完了今天最重要的一件', false, {
        icon: 'award',
        action: { label: '撤销', fn: async () => { await invoke('reopen_item', { id }); } },
      });
      return;
    }
    case 'focus-skip': case 'focus-next': case 'focus-reset': case 'focus-follow': {
      btn.disabled = true;
      const card = btn.closest('.focus');
      if (card && act !== 'focus-follow') card.classList.add('busy');
      if (card && hasKey() && act !== 'focus-follow') {
        const sub = card.querySelector('.fc-sub') || card.querySelector('.fc-h b').insertAdjacentElement('afterend', document.createElement('span'));
        sub.className = 'fc-sub';
        sub.textContent = 'AI 正在挑…';
      }
      try {
        const r = await invoke('focus_act', { act: act.slice(6) });
        state.focus = r;
        if (act === 'focus-follow') toast('记好了：今天 17:00 提醒你跟进', false, { icon: 'bell' });
        else if (act === 'focus-skip' && !r.focus.key) toast('今天没有别的急事了');
      } finally {
        await renderList();
      }
      return;
    }
  }
}

// ---------- 周 / 月回顾 ----------

const ymdOf = (d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
function thisPeriod(kind) {
  const d = new Date();
  return kind === 'month' ? `month:${d.getFullYear()}-${pad(d.getMonth() + 1)}` : `week:${ymdOf(d)}`;
}

async function periodCard() {
  const key = state.revPeriod || thisPeriod('week');
  let r;
  try { r = await invoke('period_review', { period: key }); } catch (e) { return ''; }
  state.revData = r;
  const isWeek = r.key.startsWith('week:');
  const unit = isWeek ? '周' : '月';
  const delta = (a, b, u) => {
    if (!b && !a) return '';
    const d = a - b;
    return d > 0 ? `比上${unit}多 ${d} ${u}` : d < 0 ? `比上${unit}少 ${-d} ${u}` : `和上${unit}一样`;
  };
  const tile = (label, v, unitTxt, sub) => `<div class="rv-tile"><div class="tl">${label}</div><div class="tv">${v}<small>${unitTxt}</small></div><div class="ts">${sub}</div></div>`;
  const rate = r.on_time == null ? '—' : Math.round(r.on_time * 100);
  const busiest = r.busiest ? (() => { const d = parseDt(r.busiest[0] + ' 00:00:00'); return `${d.getMonth() + 1}月${d.getDate()}日 ${WD[d.getDay()]}完成最多（${r.busiest[1]} 件）`; })() : '';
  let h = `<div class="card review-card">
    <div class="card-head"><h3>${r.name ? `${r.name}回顾` : `${unit}回顾`}</h3><span class="sub">${esc(r.label)}${r.current ? ' · 进行中' : ''}</span><div class="spacer"></div>
      <div class="seg"><button class="${isWeek ? 'on' : ''}" data-act="rev-kind" data-kind="week">周</button><button class="${isWeek ? '' : 'on'}" data-act="rev-kind" data-kind="month">月</button></div>
      <button class="icon-btn" data-act="rev-go" data-key="${esc(r.prev)}" title="上一${unit}">${icon('chevronLeft')}</button>
      <button class="icon-btn" data-act="rev-go" data-key="${esc(r.next || '')}" ${r.next ? '' : 'disabled'} title="下一${unit}">${icon('chevronRight')}</button></div>`;
  // AI 总结
  const sub = r.ai ? `AI 写于 ${fmtDone(r.at)}${r.outdated ? ' · 之后又有新记录' : ''}` : hasKey() ? '' : '按数据自动拼的';
  h += `<div class="rv-sum ${r.ai ? 'ai' : ''}">${icon('sparkle')}<div class="grow"><p>${esc(r.text)}</p>
      <div class="rv-sum-f"><span class="sub">${sub}</span><span class="sp"></span>
      ${hasKey() ? `<button class="btn sm ${r.ai && !r.outdated ? 'ghost' : 'primary'}" data-act="rev-ai">${r.ai ? '重新总结' : `AI 总结这${unit}`}</button>` : '<a data-act="go-settings">设置 AI</a> 后能让 AI 写总结'}</div></div></div>`;
  h += `<div class="rv-tiles">
    ${tile('记了', r.created, '条', delta(r.created, r.created_prev, '条'))}
    ${tile('完成', r.done, '件', delta(r.done, r.done_prev, '件'))}
    ${tile('按时完成', rate, r.on_time == null ? '' : '%', r.on_time == null ? '没有带时间的' : '有时间的待办')}
    ${tile('有记录', r.active_days, `/ ${r.days} 天`, busiest)}
    ${r.plan_total ? tile('周计划', r.plan_done, `/ ${r.plan_total}`, `划掉 ${Math.round((r.plan_done / r.plan_total) * 100)}%`) : ''}
  </div>`;
  if (isWeek && r.current) h += await weekPart();
  // 时间花在哪
  const bars = (list, colorOf, label) => {
    if (!list.length) return '';
    const max = list[0].n;
    return `<div class="rv-col"><div class="rv-h">${label}</div>${list.map((c) => `<div class="bar-row" title="提到 ${c.n} 次，完成 ${c.done} 件">
      <span class="bl">${colorOf ? `<i class="dot" style="--c:${colorOf(c.name)}"></i>` : ''}${esc(c.name)}</span>
      <span class="track"><i style="width:${Math.max(4, (c.n / max) * 100).toFixed(1)}%;--c:${colorOf ? colorOf(c.name) : 'var(--accent)'}"></i></span>
      <span class="bv">${c.n}</span></div>`).join('')}</div>`;
  };
  const catCol = (n) => (catIndex(n) >= 0 ? catColor(catIndex(n)) : 'var(--text-3)');
  const where = bars(r.customers, null, '打交道最多的客户') + bars(r.categories, catCol, '按分类');
  if (where) h += `<div class="rv-where"><div class="rv-title">时间花在哪</div><div class="rv-cols">${where}</div></div>`;
  // 做完的、拖着的
  const more = state.revMore;
  const fin = more ? r.finished : r.finished.slice(0, 6);
  if (r.finished.length) {
    h += `<div class="rv-title">做完的事 <span class="n">${r.done}</span></div><div class="rv-list">${fin.map((l) => `<div class="rv-li" data-act="rev-item" data-id="${l.id}">${icon('checkCircle')}<span class="tx">${esc(l.title)}</span><span class="when">${fmtDone(l.at)}</span></div>`).join('')}
      ${r.finished.length > 6 ? `<button class="btn sm ghost" data-act="rev-more">${more ? '收起' : `展开全部 ${r.finished.length} 件`}</button>` : ''}</div>`;
  }
  if (r.dragging.length) {
    h += `<div class="rv-title">一直拖着的</div><div class="rv-list drag">${r.dragging.map((l) => `<div class="rv-li" data-act="rev-item" data-id="${l.id}">${icon('clock')}<span class="tx">${esc(l.title)}</span><span class="when">${l.postponed >= 2 ? `推了 ${l.postponed} 次` : `${l.days} 天`}</span></div>`).join('')}</div>`;
  }
  return h + '</div>';
}

async function reviewAction(act, btn) {
  switch (act) {
    case 'rev-kind':
      state.revPeriod = thisPeriod(btn.dataset.kind);
      state.revMore = false;
      return renderReview();
    case 'rev-go':
      if (!btn.dataset.key) return;
      state.revPeriod = btn.dataset.key;
      state.revMore = false;
      return renderReview();
    case 'rev-more':
      state.revMore = !state.revMore;
      return renderReview();
    case 'rev-item': {
      const id = Number(btn.dataset.id);
      const all = [...(await invoke('list_items', { view: 'all', category: null, query: null })), ...(await invoke('list_items', { view: 'done', category: null, query: null }))];
      const it = all.find((i) => i.id === id);
      if (it) return revealItem(it);
      return;
    }
    case 'rev-ai': {
      btn.disabled = true;
      btn.textContent = 'AI 正在写…';
      try {
        // 本周的「发现」一起重写
        const cur = state.revData.current && state.revData.key.startsWith('week:');
        const jobs = [invoke('review_summarize', { period: state.revData.key })];
        if (cur) jobs.push(invoke('week_refresh').catch(() => false));
        await Promise.all(jobs);
      } finally {
        await renderReview();
      }
      return;
    }
  }
}

listen('focus-changed', () => {
  if (state.view === 'today' && !state.query && !state.category) refresh();
});
