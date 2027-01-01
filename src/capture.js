const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const inp = document.getElementById('inp');
const hint = document.getElementById('hint');
const pv = document.getElementById('preview-cap');
const capBox = document.querySelector('.cap-box');
const msgEl = document.getElementById('cap-msg');
let busy = false;

function setHint(text, cls = '') {
  hint.textContent = text;
  hint.className = 'cap-hint ' + cls;
}

// 改待办、随口问的面板：窗口跟着变高
const ask = askPanel(document.getElementById('cap-panel'), {
  onNew: (raw) => save(raw),
  onApplied: (changes) => {
    busy = true;
    setHint(changedText(changes), 'ok');
    hideTimer = setTimeout(hide, 1200);
  },
  onResize: fitWindow,
});

// 话筒：说完转成文字填进输入框，看一眼再回车
const mic = voiceButton(document.getElementById('mic'), {
  onText: (text) => {
    inp.value = (inp.value.trim() ? inp.value.trim() + ' ' : '') + text;
    inp.focus();
    updatePreview();
    setHint('听到了，没问题就按回车', 'ok');
  },
  onState: (st, text) => {
    document.body.classList.toggle('listening', st === 'rec');
    showMsg(st === 'err' ? text : '');
    if (st === 'rec' || st === 'busy') setHint(text, 'rec');
    else if (st === 'idle') setHint('回车保存 · Esc 取消');
    else setHint('Esc 取消');
  },
});

// 比较长的提示（比如麦克风用不了）放在输入框下面，窗口跟着变高
function showMsg(text) {
  if (msgEl.textContent === text) return;
  msgEl.textContent = text;
  fitWindow();
}

function fitWindow() {
  const open = !!ask.state || !!msgEl.textContent;
  document.body.classList.toggle('has-panel', open);
  if (ask.state) {
    const st = ask.state;
    if (st.loading) setHint('Esc 取消');
    else if (st.kind === 'edit') setHint(ask.canApply() ? '回车确认 · Esc 取消' : 'Esc 取消');
    else setHint('可以接着问 · 回车关闭');
  }
  invoke('fit_capture', { height: open ? capBox.offsetHeight + 2 : 96 });
}

// 窗口一出来就能打字：输入框在关窗时清空，这里不再清，免得把刚打的字吞掉
async function onOpen() {
  clearTimeout(hideTimer);
  busy = false;
  // 弹出来时轻轻放大、淡入
  capBox.classList.remove('pop');
  void capBox.offsetWidth;
  capBox.classList.add('pop');
  ask.close();
  showMsg('');
  setHint('回车保存 · Esc 取消');
  inp.focus();
  const pre = await invoke('capture_prefill');
  if (pre && !inp.value.trim()) {
    inp.value = pre;
    inp.select();
    setHint('已带入刚复制的内容 · 回车保存');
  } else if (inp.value.trim()) setHint('上次没写完的 · 回车保存 · 直接打字就换掉');
  updatePreview();
}

let hideTimer = null;
// 点到别处收起的（比如切去查单号），打了一半的字留着，再打开接着写；按 Esc、保存了才清空
function hide(keep = false) {
  clearTimeout(hideTimer);
  mic.cancel();
  if (!keep) inp.value = '';
  else if (inp.value) inp.select(); // 再打开时是选中的：直接打字就换成新的，按方向键接着写
  pv.innerHTML = '';
  msgEl.textContent = '';
  invoke('hide_window', { label: 'capture' });
}

// 边输入边预览会排到哪里；要改已有待办或者在提问的，提示回车以后会做什么
let timer;
async function updatePreview() {
  const v = inp.value.trim();
  if (!v) { pv.innerHTML = ''; return; }
  const kind = await invoke('input_intent', { raw: v });
  const html = kind === 'new' ? previewText(await invoke('preview_item', { raw: v, onDate: null })) : intentPreview(kind);
  // 0.24：一大段、好几件事 → 可以去收件箱拆成多条
  const multi = kind === 'new' && v.length >= 40 && (await invoke('inbox_looks_multi', { text: v }));
  if (inp.value.trim() !== v) return;
  pv.innerHTML = html;
  if (multi) setHint('像是好几件事 · Tab 拆成多条', 'ok');
  else if (hint.textContent.startsWith('像是好几件事')) setHint('回车保存 · Esc 取消');
  multiText = multi ? v : '';
}
let multiText = '';

// 放进主窗口的收件箱拆开（AI 拆成多条，确认后保存）
function toInbox(text) {
  busy = true;
  invoke('open_inbox', { text });
  inp.value = '';
  pv.innerHTML = '';
  multiText = '';
  hide();
}

// 粘贴了好几行（邮件、聊天记录）：直接放进收件箱拆开
inp.addEventListener('paste', (e) => {
  const text = (e.clipboardData || window.clipboardData).getData('text') || '';
  if (text.split(/\r?\n/).filter((l) => l.trim()).length < 2) return;
  e.preventDefault();
  toInbox(text);
});
inp.addEventListener('input', () => {
  if (msgEl.textContent) showMsg('');
  clearTimeout(timer);
  timer = setTimeout(updatePreview, 120);
});

listen('capture-open', onOpen);

async function save(v) {
  busy = true;
  try {
    const today = ymd(new Date());
    const before = await invoke('stats', { start: today }).catch(() => null);
    const item = await invoke('add_item', { raw: v });
    const after = await invoke('stats', { start: today }).catch(() => null);
    // 今天第一条接上了连续记录，顺便说一声
    const streak = before && after && !before.recorded_today && after.streak >= 2 ? ` · 连续记录 ${after.streak} 天` : '';
    pv.innerHTML = '';
    setHint(`已记到「${targetName(item)}」${item.kind !== 'none' && item.due_at ? ' · ' + fmtWhen(item) : ''}${streak}`, 'ok');
    inp.value = '';
    hideTimer = setTimeout(hide, streak ? 1500 : 900);
  } catch (err) {
    inp.value = v;
    setHint('保存失败：' + err, 'err');
    busy = false;
  }
}

inp.addEventListener('keydown', async (e) => {
  // 正在录音：回车结束、Esc 取消
  if (mic.recording && (e.key === 'Enter' || e.key === 'Escape')) {
    e.preventDefault();
    if (e.key === 'Enter') mic.finish();
    else mic.cancel();
    return;
  }
  if (e.key === 'Escape') { hide(); return; }
  if (e.key === 'Tab' && multiText && inp.value.trim() === multiText) { e.preventDefault(); toInbox(multiText); return; }
  if (mic.busy && e.key === 'Enter') { e.preventDefault(); return; }
  // 中文输入法选字时按的回车不算保存
  if (e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
  e.preventDefault();
  const v = inp.value.trim();
  if (busy) return;
  if (!v) {
    // 面板开着时直接回车：确认修改，或者关掉回答
    if (ask.canApply()) ask.apply();
    else if (ask.state && ask.state.kind === 'ask' && !ask.state.loading) hide();
    return;
  }
  const kind = await invoke('input_intent', { raw: v });
  pv.innerHTML = '';
  if (kind === 'new') {
    ask.close();
    return save(v);
  }
  inp.value = '';
  ask.start(kind, v);
});

// 点了面板里的按钮、勾选框以后，焦点回到输入框，回车、Esc 照样能用
document.getElementById('cap-panel').addEventListener('click', () => setTimeout(() => inp.focus(), 0));

// 点到别处就收起；录音时不收（第一次用麦克风系统会弹窗问权限）
window.addEventListener('blur', () => { if (!busy && !mic.active) hide(true); });

// 不弹浏览器的右键菜单（输入框里保留剪切、复制、粘贴）
document.addEventListener('contextmenu', (e) => { if (!(e.target.closest && e.target.closest('input, textarea'))) e.preventDefault(); });
