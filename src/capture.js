const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const inp = document.getElementById('inp');
const hint = document.getElementById('hint');
let busy = false;

function setHint(text, cls = '') {
  hint.textContent = text;
  hint.className = 'cap-hint ' + cls;
}

async function onOpen() {
  busy = false;
  setHint('回车保存 · Esc 取消');
  const pre = await invoke('capture_prefill');
  inp.value = pre || '';
  inp.focus();
  if (pre) {
    inp.select();
    setHint('已带入刚复制的内容 · 回车保存 · Esc 取消');
  }
}

function hide() {
  invoke('hide_window', { label: 'capture' });
}

listen('capture-open', onOpen);

inp.addEventListener('keydown', async (e) => {
  if (e.key === 'Escape') { hide(); return; }
  // 中文输入法选字时按的回车不算保存
  if (e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
  e.preventDefault();
  const v = inp.value.trim();
  if (!v || busy) return;
  busy = true;
  try {
    const item = await invoke('add_item', { raw: v });
    setHint('已记录：' + fmtWhen(item) + (item.needs_review ? '（没说时间，用了默认）' : ''), 'ok');
    inp.value = '';
    setTimeout(hide, 900);
  } catch (err) {
    setHint('保存失败：' + err, 'err');
    busy = false;
  }
});

window.addEventListener('blur', () => { if (!busy) hide(); });
