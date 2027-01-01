// ---------- AI 助手：今日简报、拖延提醒、AI 起草周计划 ----------
// 用到 main.js 里的 state、invoke、listEl、toast、renderList 等

// 简报平时收成一行（待办才是主角），点一下展开；展开、收起会记住
const BRIEF_OPEN = 'brief-open';

// 「今天」页顶上的简报卡片
async function briefCard() {
  let b;
  try { b = await invoke('daily_brief'); } catch (e) { return ''; }
  state.brief = b;
  if (localStorage.getItem(BRIEF_OPEN) !== '1') {
    return `<button class="brief mini" data-act="brief-show" title="展开今日简报">${icon('sparkle')}<b>今日简报</b><span class="tx">${esc(b.text)}</span>${b.facts.nudges.length ? `<span class="bn-n">${b.facts.nudges.length} 件拖着的</span>` : ''}${icon('down')}</button>`;
  }
  const at = b.at ? parseDt(b.at) : null;
  const sub = b.making ? 'AI 正在写…' : b.ai && at ? `AI 写于 ${pad(at.getHours())}:${pad(at.getMinutes())}` : '';
  return `<div class="brief">
    <div class="brief-h">${icon('sparkle')}<b>今日简报</b><span class="sub">${sub}</span><span class="sp"></span>
      <button class="icon-btn xs" data-act="brief-refresh" title="按现在的情况重新写一遍">${icon('refresh')}</button>
      <button class="icon-btn xs" data-act="brief-hide" title="收起">${icon('up')}</button></div>
    <p class="brief-tx">${esc(b.text)}</p>
    ${b.facts.nudges.length ? `<div class="nudges">${b.facts.nudges.map(nudgeRow).join('')}</div>` : ''}
  </div>`;
}

function nudgeRow(n) {
  let main, sub, btns;
  const later = '<button class="btn sm ghost" data-act="nudge-later" title="一周内不再提醒这一条">先不管</button>';
  if (n.kind === 'code') {
    main = `<b>${esc(n.code)}</b> 已经 ${n.days} 天没动静了`;
    sub = n.title ? `最近一条：${esc(n.title)}` : '';
    btns = `<button class="btn sm" data-act="nudge-follow" title="记一条「跟进 ${esc(n.code)}」，今天提醒">今天跟进</button>${later}`;
  } else if (n.kind === 'postponed') {
    main = `「${esc(n.title)}」已经往后推了 ${n.times} 次`;
    sub = '一直推的话，先放进「待安排」，想好了再排时间';
    btns = `<button class="btn sm" data-act="nudge-someday">放进待安排</button>${later}`;
  } else {
    main = `「${esc(n.title)}」已经过期 ${n.days} 天`;
    sub = '做完了就打勾；暂时做不了就放进「待安排」';
    btns = `<button class="btn sm" data-act="nudge-someday">放进待安排</button>${later}`;
  }
  return `<div class="nudge ${n.kind}" data-key="${esc(n.key)}"><span class="nd-ic">${icon(n.kind === 'code' ? 'clock' : 'bell')}</span>
    <div class="grow"><div class="nd-t">${main}</div>${sub ? `<div class="nd-s">${sub}</div>` : ''}</div><div class="nd-b">${btns}</div></div>`;
}

async function assistAction(act, btn) {
  switch (act) {
    case 'brief-hide':
      localStorage.removeItem(BRIEF_OPEN);
      return renderList();
    case 'brief-show':
      localStorage.setItem(BRIEF_OPEN, '1');
      return renderList();
    case 'brief-refresh': {
      btn.classList.add('spin');
      btn.disabled = true;
      try { await invoke('refresh_brief'); } finally { await renderList(); }
      return toast(hasKey() ? '简报已按现在的情况重写' : '简报已更新（设置 AI 后会写得更自然）');
    }
    case 'nudge-follow': case 'nudge-later': case 'nudge-someday': {
      const key = btn.closest('.nudge').dataset.key;
      const a = act.slice(6);
      const id = await invoke('nudge_act', { key, act: a });
      if (a === 'follow') {
        state.flashId = id;
        toast('记好了：今天提醒你跟进', false, { icon: 'bell' });
      } else if (a === 'someday') toast('已放进「待安排」');
      else toast('好的，一周内不再提醒这一条');
      return renderList();
    }
  }
}

// ---------- AI 起草周计划 ----------

function draftPanel() {
  const d = state.planDraft;
  if (!d) return '';
  if (d.loading) {
    return `<div class="draft loading">${icon('sparkle')}<span>${hasKey() ? 'AI 正在看你上周的计划、待办和最近记的事，帮你起草…' : '正在按这周要做的待办列一份…'}</span></div>`;
  }
  const n = d.picked.size;
  let rows = '';
  for (const sec of state.planData ? state.planData.sections : []) {
    const list = d.lines.map((l, i) => [l, i]).filter(([l]) => l.section === sec);
    if (!list.length) continue;
    rows += `<div class="draft-sec">${esc(sec)}</div>` + list.map(([l, i]) => `<label class="draft-row">
      <input type="checkbox" data-draft-i="${i}" ${d.picked.has(i) ? 'checked' : ''} /><span class="tx">${esc(l.text)}</span>${l.why ? `<span class="why">${esc(l.why)}</span>` : ''}</label>`).join('');
  }
  return `<div class="draft">
    <div class="draft-h">${icon('sparkle')}<b>${d.ai ? 'AI 起草的计划' : '按待办列的计划'}</b><span class="sub">勾选要的，加进${planTitle(state.planData)}</span><span class="sp"></span>
      <button class="icon-btn xs" data-act="draft-close" title="关闭">${icon('up')}</button></div>
    ${d.note ? `<p class="draft-note">${esc(d.note)}${!hasKey() ? ' <a data-act="go-settings">设置 AI</a> 后会结合上周计划和最近记的事来起草。' : ''}</p>` : ''}
    ${rows ? `<div class="draft-list">${rows}</div>` : ''}
    <div class="draft-f">${d.lines.length ? `<button class="btn sm primary" data-act="draft-add" ${n ? '' : 'disabled'}>加入选中的 ${n} 项</button>` : ''}
      <button class="btn sm ghost" data-act="draft-close">${d.lines.length ? '不用了' : '关闭'}</button>
      ${d.lines.length ? '<span class="hint">加进去以后还能改字、删掉</span>' : ''}</div>
  </div>`;
}

async function draftAction(act) {
  switch (act) {
    case 'plan-draft': {
      if (state.planDraft && state.planDraft.loading) return;
      const week = state.planData ? state.planData.week : null;
      state.planDraft = { loading: true, week };
      renderPlan();
      try {
        const r = await invoke('plan_draft', { week });
        state.planDraft = { lines: r.lines, ai: r.ai, note: r.note, picked: new Set(r.lines.map((_, i) => i)), week };
      } catch (err) {
        state.planDraft = null;
        toast(String(err), true);
      }
      return renderPlan();
    }
    case 'draft-close':
      state.planDraft = null;
      return renderPlan();
    case 'draft-add': {
      const d = state.planDraft;
      const bySec = new Map();
      [...d.picked].sort((a, b) => a - b).forEach((i) => {
        const l = d.lines[i];
        if (!bySec.has(l.section)) bySec.set(l.section, []);
        bySec.get(l.section).push(l.text);
      });
      for (const [section, texts] of bySec) await invoke('plan_add', { week: d.week || state.planData.week, section, texts, after: null });
      state.planDraft = null;
      toast(`加进了 ${d.picked.size} 项，还能点文字修改`);
      return renderPlan();
    }
  }
}

listEl.addEventListener('change', (e) => {
  const i = e.target.dataset && e.target.dataset.draftI;
  if (i === undefined || !state.planDraft || !state.planDraft.picked) return;
  if (e.target.checked) state.planDraft.picked.add(Number(i));
  else state.planDraft.picked.delete(Number(i));
  const b = listEl.querySelector('[data-act="draft-add"]');
  if (b) {
    b.textContent = `加入选中的 ${state.planDraft.picked.size} 项`;
    b.disabled = !state.planDraft.picked.size;
  }
});
