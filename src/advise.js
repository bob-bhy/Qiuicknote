// ---------- AI 洞察：优先级、超载提醒、待安排的时间建议、每周洞察（0.18.0） ----------
// 用到 main.js 里的 state、invoke、listEl、toast、renderList、renderReview、hasKey 等

const PRIO_CN = { high: '高', mid: '中', low: '低' };
const PRIO_SRC = { user: '你自己设的', ai: 'AI 判断', rule: '按规则判断' };

// 列表上标题前面的「高 / 中 / 低」
function prioBadge(it) {
  if (it.done || !it.prio || !state.settings || state.settings.prio_on === false) return '';
  const tip = `优先级${PRIO_CN[it.prio]}：${it.prio_why || ''}（${PRIO_SRC[it.prio_src] || ''}）· 右键可以改`;
  return `<span class="prio p-${it.prio} ${it.prio_src === 'user' ? 'mine' : ''}" title="${esc(tip)}">${PRIO_CN[it.prio]}</span>`;
}

// 右键菜单里的「优先级」
function prioMenu(it) {
  const set = (level) => async () => {
    await invoke('set_prio', { id: it.id, level });
    toast(level ? `已设成优先级${PRIO_CN[level]}` : hasKey() ? '交给 AI 判断了' : '按规则自动判断');
  };
  const mine = it.prio_src === 'user';
  const sub = ['high', 'mid', 'low'].map((l) => ({ label: `优先级${PRIO_CN[l]}`, icon: 'flame', on: mine && it.prio === l, fn: set(l) }));
  sub.push({ sep: true }, { label: hasKey() ? '交给 AI 判断' : '自动判断', icon: 'sparkle', on: !mine, fn: set('') });
  if (hasKey()) {
    sub.push({ label: '让 AI 把全部重新判断一遍', icon: 'refresh', fn: async () => {
      toast('AI 正在重新判断优先级…');
      const ok = await invoke('prio_refresh');
      toast(ok ? 'AI 重新判断好了' : 'AI 这次没判断成，先按规则标着', !ok);
    } });
  }
  return { label: `优先级${it.prio ? '：' + PRIO_CN[it.prio] : ''}`, icon: 'flame', sub };
}

async function loadAdvise() {
  try { state.adv = await invoke('advise_get'); } catch (e) { state.adv = null; }
  return state.adv;
}

// 「今天」「未来7天」：哪天排太满了
function overloadCards() {
  const a = state.adv;
  if (!a || !a.overloads.length) return '';
  return a.overloads.map((o) => {
    const rows = o.moves.map((m) => `<div class="ov-row"><span class="prio p-${m.level}">${PRIO_CN[m.level]}</span><span class="ov-t">${esc(m.title)}</span>
      <span class="ov-to">${icon('arrowRight')}${esc(m.to_label)}</span></div>`).join('');
    const body = o.moves.length
      ? `<p class="adv-s">一天最好不超过 ${o.max} 件。建议把这 ${o.moves.length} 件不那么急的挪到空一点的日子（时刻不变）：</p><div class="ov-list">${rows}</div>`
      : `<p class="adv-s">一天最好不超过 ${o.max} 件，可这天的都是要紧的事，挪不动。能交给别人的先交出去，或者早点开始。</p>`;
    return `<div class="adv over" data-day="${esc(o.day)}">
      <div class="adv-h">${icon('calendar')}<b>${esc(o.label)}排了 ${o.count} 件，有点满</b><span class="sp"></span>
        <button class="icon-btn xs" data-act="ov-ok" title="不用，就这样">${icon('x')}</button></div>
      ${body}
      <div class="adv-f">${o.moves.length ? '<button class="btn sm primary" data-act="ov-apply">照建议挪</button>' : ''}<button class="btn sm ghost" data-act="ov-ok">不用，就这样</button></div>
    </div>`;
  }).join('');
}

// 「待安排」：建议放哪天
function suggCard() {
  const a = state.adv;
  if (!a || (!a.sugg.length && !a.making)) return '';
  if (localStorage.getItem('sugg-open') !== '1') {
    const tx = a.sugg.length ? `待安排里 ${a.sugg.length} 条，想好了放哪天：${a.sugg.slice(0, 3).map((s) => s.title).join('、')}` : 'AI 正在排…';
    return `<button class="brief mini" data-act="sg-open" title="展开看看">${icon('sparkle')}<b>帮你排个日子</b><span class="tx">${esc(tx)}</span>${icon('down')}</button>`;
  }
  const ai = a.sugg.some((s) => s.ai);
  const sub = a.making ? 'AI 正在排…' : ai ? 'AI 看了每天排了多少、事情急不急' : '按每天排了多少、事情急不急排的';
  const all = state.suggMore ? a.sugg : a.sugg.slice(0, 6);
  const rows = all.map((s) => `<div class="sg-row" data-id="${s.id}">
      <div class="grow"><div class="sg-t">${esc(s.title)}</div><div class="sg-w">${s.ai ? icon('sparkle') : ''}${esc(s.why)}</div></div>
      <span class="sg-d">${esc(s.label)}</span>
      <button class="btn sm" data-act="sg-accept">接受</button><button class="btn sm ghost" data-act="sg-no" title="两周内不再建议这一条">不用</button>
    </div>`).join('');
  return `<div class="adv sugg ${a.making ? 'busy' : ''}">
    <div class="adv-h">${icon('sparkle')}<b>帮你排个日子</b><span class="sub">${sub}</span><span class="sp"></span>
      ${hasKey() ? `<button class="icon-btn xs" data-act="sg-refresh" title="让 AI 重新排">${icon('refresh')}</button>` : ''}
      <button class="icon-btn xs" data-act="sg-fold" title="收起">${icon('up')}</button></div>
    ${rows ? `<div class="sg-list">${rows}</div>` : ''}
    ${a.sugg.length > 6 ? `<button class="btn sm ghost sg-more" data-act="sg-more">${state.suggMore ? '收起' : `展开全部 ${a.sugg.length} 条`}</button>` : ''}
    <div class="adv-f">${a.sugg.length ? `<button class="btn sm primary" data-act="sg-all">全部接受（${a.sugg.length} 条）</button><span class="hint">接受后那天上午 9 点提醒，之后还能改</span>` : ''}
      ${!hasKey() ? '<span class="hint"><a data-act="go-settings">设置 AI</a> 后排得更聪明</span>' : ''}</div>
  </div>`;
}

// 「回顾」页：本周洞察
async function weekCard() {
  let w;
  try { w = await invoke('week_insight'); } catch (e) { return ''; }
  const at = w.at ? parseDt(w.at) : null;
  const sub = w.making ? 'AI 正在看…' : at ? `AI 写于 ${at.getMonth() + 1}月${at.getDate()}日 ${pad(at.getHours())}:${pad(at.getMinutes())}` : hasKey() ? '' : '按数据算出来的';
  let h = `<div class="card adv-week ${w.making ? 'busy' : ''}"><div class="card-head"><h3>${icon('sparkle')}本周洞察</h3><span class="sub">${sub}</span><div class="spacer"></div>
    ${hasKey() && w.facts.length ? `<button class="btn sm ${w.lines.length ? 'ghost' : 'primary'}" data-act="wk-refresh">${w.lines.length ? 'AI 重新看看' : '让 AI 看看'}</button>` : ''}</div>`;
  if (!w.facts.length) return h + '<p class="wk-none">最近还看不出什么规律，多记几天再来看。</p></div>';
  if (w.lines.length) h += `<ul class="wk-ai">${w.lines.map((l) => `<li>${esc(l)}</li>`).join('')}</ul>`;
  h += `${w.lines.length ? '<div class="wk-sub">依据</div>' : ''}<div class="wk-facts ${w.lines.length ? 'small' : ''}">${w.facts.map((f) => `<div class="wk-f">${icon(f.icon)}<span>${esc(f.text)}</span></div>`).join('')}</div>`;
  if (!hasKey()) h += '<p class="wk-none"><a data-act="go-settings">设置 AI</a> 后，AI 会把这些写成具体的建议。</p>';
  return h + '</div>';
}

async function adviseAction(act, btn) {
  switch (act) {
    case 'sg-open': case 'sg-fold':
      if (act === 'sg-open') localStorage.setItem('sugg-open', '1');
      else localStorage.removeItem('sugg-open');
      return renderList();
    case 'ov-apply': case 'ov-ok': {
      const day = btn.closest('.adv').dataset.day;
      btn.disabled = true;
      const n = await invoke('overload_act', { day, act: act.slice(3) });
      toast(act === 'ov-apply' ? `挪好了 ${n} 件` : '好的，这天就这样', false, act === 'ov-apply' ? { icon: 'calendar' } : {});
      return renderList();
    }
    case 'sg-accept': case 'sg-no': {
      const row = btn.closest('.sg-row');
      const id = Number(row.dataset.id);
      const s = state.adv.sugg.find((x) => x.id === id);
      row.classList.add('leaving');
      await invoke('sugg_act', { ids: [id], act: act.slice(3) });
      toast(act === 'sg-accept' ? `已排到${s ? s.label : ''}` : '好的，两周内不再建议这一条');
      return renderList();
    }
    case 'sg-all': {
      btn.disabled = true;
      const n = await invoke('sugg_act', { ids: state.adv.sugg.map((s) => s.id), act: 'accept' });
      toast(`排好了 ${n} 条，到那天上午 9 点提醒你`, false, { icon: 'calendar' });
      return renderList();
    }
    case 'sg-more':
      state.suggMore = !state.suggMore;
      return renderList();
    case 'sg-refresh': {
      btn.disabled = true;
      btn.classList.add('spin');
      const card = btn.closest('.adv');
      if (card) { card.classList.add('busy'); card.querySelector('.sub').textContent = 'AI 正在排…'; }
      const ok = await invoke('sugg_refresh');
      if (!ok) toast('AI 这次没排成，先用按规则排的', true);
      return renderList();
    }
    case 'wk-refresh': {
      btn.disabled = true;
      btn.textContent = 'AI 正在看…';
      const ok = await invoke('week_refresh');
      if (!ok) toast('AI 这次没写成，先看数据', true);
      return renderReview();
    }
  }
}

listen('week-insight', () => {
  if (state.view === 'review' && !state.query) renderReview();
});
