// ---------- 0.24.0：日报、周报 ----------
// 按完成的待办、跟进记录、在等客户 / 内部的、周计划和接下来的安排，拼出一份中文日报 / 周报，一点就能复制发给领导。
// 设置了 AI 可以让 AI 改写得更通顺（只用记录里的事实）。
// 用到 main.js 里的 state、invoke、listEl、toast、renderHead、hasKey 等

state.report = { kind: 'day', date: null, data: null, mode: 'ai', edited: null, busy: false };

function reportHead() {
  const rp = state.report;
  const r = rp.data;
  const isDay = rp.kind === 'day';
  const unit = isDay ? '天' : '周';
  return {
    title: isDay ? '日报' : '周报',
    sub: r ? `${r.label}${r.current ? (isDay ? ' · 今天' : ' · 本周') : ''}` : '',
    extra: `<div class="spacer"></div><div class="rp-head">
      <div class="seg"><button class="${isDay ? 'on' : ''}" data-act="rp-kind" data-kind="day">日报</button><button class="${isDay ? '' : 'on'}" data-act="rp-kind" data-kind="week">周报</button></div>
      ${r && !r.current ? `<button class="btn sm" data-act="rp-go" data-date="">${isDay ? '今天' : '本周'}</button>` : ''}
      <button class="icon-btn" data-act="rp-go" data-date="${r ? esc(r.prev) : ''}" title="上一${unit}">${icon('chevronLeft')}</button>
      <button class="icon-btn" data-act="rp-go" data-date="${r && r.next ? esc(r.next) : ''}" ${r && r.next ? '' : 'disabled'} title="下一${unit}">${icon('chevronRight')}</button></div>`,
  };
}

function reportText() {
  const rp = state.report;
  const r = rp.data;
  if (!r) return '';
  if (rp.edited !== null) return rp.edited;
  return rp.mode === 'ai' && r.ai_text ? r.ai_text : r.text;
}

async function renderReport() {
  const rp = state.report;
  const tok = renderSeq;
  let r;
  try {
    r = await invoke('report_get', { kind: rp.kind, date: rp.date });
  } catch (e) {
    listEl.innerHTML = `<div class="banner">${icon('bell')}<div class="grow">${esc(String(e))}</div></div>`;
    return;
  }
  if (tok !== renderSeq || state.view !== 'report') return;
  rp.data = r;
  renderHead();
  const isDay = rp.kind === 'day';
  const text = reportText();
  const lines = text.split('\n').length;
  const stat = (n, label) => `<span class="rp-stat"><b>${n}</b>${label}</span>`;
  const stats = stat(r.done, '件完成') + stat(r.follows, '件跟进') + (r.current ? stat(r.waiting, '件在等对方') + stat(r.planned, isDay ? '件明天要做' : '件下周要做') : '');
  const ai = hasKey();
  const hasAi = !!r.ai_text;
  const showingAi = hasAi && rp.mode === 'ai';
  let note = '';
  if (rp.edited !== null) note = `改过了，复制的是改过的。<a data-act="rp-reset">恢复</a>`;
  else if (showingAi) note = `AI 改写于 ${fmtDone(r.ai_at)}${r.outdated ? ' · 之后又有新记录，可以重新改写' : ''}`;
  else note = '可以直接在上面改，改完再复制';
  listEl.innerHTML = `<div class="card report-card">
    <div class="rp-top"><div class="rp-stats">${stats}</div><span class="sp"></span>
      ${hasAi ? `<div class="seg"><button class="${showingAi ? 'on' : ''}" data-act="rp-mode" data-mode="ai">AI 改写</button><button class="${showingAi ? '' : 'on'}" data-act="rp-mode" data-mode="raw">按记录</button></div>` : ''}</div>
    <textarea class="rp-text" spellcheck="false" rows="${Math.min(40, Math.max(8, lines + 1))}">${esc(text)}</textarea>
    <div class="rp-f">
      <button class="btn primary" data-act="rp-copy">${icon('text')}复制${isDay ? '日报' : '周报'}</button>
      ${ai ? `<button class="btn ${rp.busy ? 'busy' : ''}" data-act="rp-ai" ${rp.busy || r.empty ? 'disabled' : ''}>${icon('sparkle')}${rp.busy ? 'AI 正在写…' : hasAi ? '重新改写' : 'AI 写得更通顺'}</button>`
        : '<span class="hint"><a data-act="go-settings">设置 AI</a> 后可以让 AI 改写得更通顺</span>'}
      <span class="sp"></span><span class="hint">${note}</span>
    </div>
  </div>
  <p class="rp-tip">${icon('sparkle')}内容来自：完成的待办、「已跟进」时写的那句话${isDay ? '' : '、本周计划'}、接下来排好的事。跟进时随手写一句结果，${isDay ? '日报' : '周报'}就更具体。</p>`;
}

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch (e) {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand('copy');
    ta.remove();
    return ok;
  }
}

async function reportAction(act, btn) {
  const rp = state.report;
  switch (act) {
    case 'rp-kind':
      if (rp.kind === btn.dataset.kind) return;
      Object.assign(rp, { kind: btn.dataset.kind, date: null, data: null, edited: null, mode: 'ai' });
      renderHead();
      return renderReport();
    case 'rp-go':
      if (btn.disabled) return;
      Object.assign(rp, { date: btn.dataset.date || null, edited: null, mode: 'ai' });
      return renderReport();
    case 'rp-mode':
      rp.mode = btn.dataset.mode;
      rp.edited = null;
      return renderReport();
    case 'rp-reset':
      rp.edited = null;
      return renderReport();
    case 'rp-copy': {
      const ta = listEl.querySelector('.rp-text');
      const ok = await copyText(ta ? ta.value : reportText());
      toast(ok ? `已复制，可以粘贴到微信、邮件里` : '没复制上，选中文字按 Ctrl+C 试试', !ok);
      return;
    }
    case 'rp-ai': {
      if (rp.busy) return;
      rp.busy = true;
      btn.disabled = true;
      btn.innerHTML = `${icon('sparkle')}AI 正在写…`;
      try {
        const r = await invoke('report_ai', { kind: rp.kind, date: rp.data ? rp.data.date : rp.date });
        rp.data = r;
        rp.mode = 'ai';
        rp.edited = null;
      } catch (e) {
        toast(String(e), true);
      } finally {
        rp.busy = false;
        if (state.view === 'report') await renderReport();
      }
      return;
    }
  }
}

listEl.addEventListener('input', (e) => {
  if (state.view === 'report' && e.target.classList.contains('rp-text')) {
    state.report.edited = e.target.value;
    const hint = listEl.querySelector('.rp-f .sp + .hint');
    if (hint) hint.innerHTML = '改过了，复制的是改过的。<a data-act="rp-reset">恢复</a>';
  }
});

// 打开日报 / 周报：从「今天」页、回顾页、托盘菜单过来
function openReport(kind = 'day') {
  Object.assign(state.report, { kind, date: null, data: null, edited: null, mode: 'ai' });
  return go('report');
}
