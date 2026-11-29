const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const inp = document.getElementById('inp');
const hint = document.getElementById('hint');
const pv = document.getElementById('preview-cap');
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
    setHint('已带入刚复制的内容 · 回车保存');
  }
  updatePreview();
}

function hide() {
  invoke('hide_window', { label: 'capture' });
}

// 边输入边预览会排到哪里
let timer;
async function updatePreview() {
  const v = inp.value.trim();
  if (!v) { pv.innerHTML = ''; return; }
  const p = await invoke('preview_item', { raw: v, onDate: null });
  if (inp.value.trim() === v) pv.innerHTML = previewText(p);
}
inp.addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(updatePreview, 120); });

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
    pv.innerHTML = '';
    setHint(`已记到「${VIEW_NAMES[targetView(item)]}」${item.kind !== 'none' && item.due_at ? ' · ' + fmtWhen(item) : ''}`, 'ok');
    inp.value = '';
    setTimeout(hide, 900);
  } catch (err) {
    setHint('保存失败：' + err, 'err');
    busy = false;
  }
});

window.addEventListener('blur', () => { if (!busy) hide(); });
