// ---------- 0.9.0：备注、子任务、附件 ----------
// 点一条待办上的「备注、子任务、附件」按钮（或「2/5」「附件 3」这些小标记），在下面展开详情。
state.detailId = null;
state.detailData = null;
state.subEdit = null;
state.focusSub = false;
const thumbs = new Map();

function fmtSize(n) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

// 列表上的小标记：子任务做了几个、几个附件、有备注
function detailChips(it) {
  let h = '';
  if (it.sub_total) h += `<button class="chip-btn ${it.sub_done === it.sub_total ? 'ok' : ''}" data-act="d-open" title="子任务：做完 ${it.sub_done} 个，一共 ${it.sub_total} 个">${ringSvg(it.sub_done, it.sub_total, it.id)}${it.sub_done}/${it.sub_total}</button>`;
  if (it.attach_count) h += `<button class="chip-btn" data-act="d-open" title="附件">${icon('clip')}${it.attach_count}</button>`;
  if (it.note && it.note.trim()) h += `<button class="chip-btn" data-act="d-open" title="${esc(it.note.slice(0, 80))}">${icon('note')}备注</button>`;
  const open = state.detailId === it.id;
  h += `<button class="link" data-act="d-open">${open ? '收起' : '详情'}</button>`;
  return h;
}

// 打开着的那条：列表刷新时重新读一遍详情
async function loadDetail(items) {
  if (state.detailId == null) return;
  if (!items.some((i) => i.id === state.detailId)) return;
  try { state.detailData = await invoke('item_detail', { id: state.detailId }); } catch (e) { state.detailId = null; state.detailData = null; }
}

function detailPanel(it) {
  const d = state.detailData;
  if (!d || d.item.id !== it.id) return '<div class="detail"><div class="muted small">读取中…</div></div>';
  const subs = d.subtasks;
  const doneN = subs.filter((x) => x.done).length;
  let h = `<div class="detail" data-id="${it.id}">`;
  h += `<textarea class="note-input" rows="${Math.min(8, Math.max(2, (d.item.note.match(/\n/g) || []).length + 1))}" placeholder="备注：联系人、报价单号、注意事项……（自动保存）" maxlength="5000">${esc(d.item.note)}</textarea>`;
  h += logSection(d);
  h += `<div class="d-sec">${icon('list')}<span>子任务</span>${subs.length ? `<span class="n">${doneN} / ${subs.length}</span>` : ''}</div>`;
  h += '<div class="subs">' + subs.map((x) => `<div class="sub ${x.done ? 'done' : ''}" data-sid="${x.id}">
      <button class="sub-check" data-act="d-sub-toggle" title="${x.done ? '取消勾选' : '做完了'}">${icon('check')}</button>
      ${state.subEdit === x.id ? `<input class="sub-edit" value="${esc(x.text)}" maxlength="300" />` : `<span class="sub-text" data-act="d-sub-edit" title="点击修改">${esc(x.text)}</span>`}
      <button class="icon-btn xs danger" data-act="d-sub-del" title="删除">${icon('x')}</button></div>`).join('') +
    `<div class="sub add">${icon('plus')}<input class="sub-input" placeholder="加一个子任务，回车接着加（可以粘贴多行）" maxlength="300" /></div></div>`;
  const atts = d.attachments;
  h += `<div class="d-sec">${icon('clip')}<span>附件</span>${atts.length ? `<span class="n">${atts.length}</span>` : ''}<div class="spacer"></div>
    <span class="hint">可以粘贴截图（${IS_MAC ? "⌘" : "Ctrl"}+V）或拖文件进来</span><button class="mini" data-act="d-att-add">${icon('plus')}添加文件</button></div>`;
  if (atts.length) {
    h += '<div class="atts">' + atts.map((a) => `<div class="att ${a.image ? 'img' : 'file'} ${a.missing ? 'missing' : ''}" data-aid="${a.id}" title="${esc(a.name)} · ${fmtSize(a.size)}${a.missing ? ' · 找不到文件' : ' · 点击打开'}">
      ${a.image && !a.missing ? `<img data-thumb="${a.id}" ${thumbs.has(a.id) ? `src="${thumbs.get(a.id)}"` : ''} alt="" />` : `<span class="att-ic">${icon('file')}</span>`}
      <span class="att-name">${esc(a.name)}</span><span class="att-size">${a.missing ? '找不到文件' : fmtSize(a.size)}</span>
      <span class="att-tools"><button class="icon-btn xs" data-act="d-att-reveal" title="在文件夹里显示">${icon('folder')}</button><button class="icon-btn xs danger" data-act="d-att-del" title="删除附件">${icon('trash')}</button></span>
    </div>`).join('') + '</div>';
  } else {
    h += '<div class="att-drop">还没有附件：报价单、合同、聊天截图都可以放在这里</div>';
  }
  if (d.item.raw.trim() !== d.item.title.trim()) h += `<div class="raw">原话：${esc(d.item.raw)}</div>`;
  return h + '</div>';
}

function afterDetailRender() {
  // 图片缩略图：按需读出来
  listEl.querySelectorAll('img[data-thumb]:not([src])').forEach(async (img) => {
    const id = Number(img.dataset.thumb);
    try {
      const src = await invoke('attachment_thumb', { id });
      thumbs.set(id, src);
      img.src = src;
    } catch (e) { img.replaceWith(Object.assign(document.createElement('span'), { className: 'att-ic', innerHTML: icon('file') })); }
  });
  const se = listEl.querySelector('.sub-edit');
  if (se) { se.focus(); se.setSelectionRange(se.value.length, se.value.length); }
  else if (state.focusSub) {
    state.focusSub = false;
    const si = listEl.querySelector('.sub-input');
    if (si) si.focus();
  }
}

// 正在写备注、子任务时不刷新列表
function detailBusy() {
  const ae = document.activeElement;
  if (!ae || !ae.closest || !ae.closest('.detail')) return false;
  if (ae.classList.contains('note-input') || ae.classList.contains('sub-edit') || ae.classList.contains('log-edit')) return true;
  return !!(ae.value || '').trim();
}

async function openDetail(id) {
  if (state.detailId === id) { state.detailId = null; state.detailData = null; return renderList(); }
  await saveNote();
  state.detailId = id;
  state.detailData = await invoke('item_detail', { id });
  state.editing = null;
  state.titleEdit = null;
  await renderList();
  const el = listEl.querySelector('.detail');
  if (el) el.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
}

async function saveNote() {
  const ta = listEl.querySelector('.note-input');
  if (!ta || !state.detailData) return;
  const id = Number(ta.closest('.detail').dataset.id);
  if (ta.value === state.detailData.item.note) return;
  state.detailData.item.note = ta.value;
  await invoke('set_note', { id, note: ta.value });
}

async function detailAction(act, btn, id) {
  if (act === 'd-open') return openDetail(id);
  const sid = btn.closest('.sub') ? Number(btn.closest('.sub').dataset.sid) : null;
  const aid = btn.closest('.att') ? Number(btn.closest('.att').dataset.aid) : null;
  if (act === 'd-sub-toggle') {
    const done = !btn.closest('.sub').classList.contains('done');
    const all = await invoke('sub_toggle', { id: sid, done });
    if (done && all) {
      const itemEl = listEl.querySelector(`.item[data-id="${id}"]`);
      if (itemEl && !itemEl.classList.contains('done')) {
        toast('子任务都做完了', false, { action: { label: '这条也完成', fn: () => completeItem(listEl.querySelector(`.item[data-id="${id}"]`), id) } });
      }
    }
    return;
  }
  if (act === 'd-sub-edit') { state.subEdit = sid; return renderList(); }
  if (act === 'd-sub-del') return invoke('sub_delete', { id: sid });
  if (act === 'd-att-add') {
    const got = await invoke('attach_pick', { itemId: id });
    if (got.length) toast(`加了 ${got.length} 个附件`);
    return;
  }
  if (act === 'd-att-reveal') return invoke('attachment_open', { id: aid, reveal: true });
  if (act === 'd-att-del') {
    if (btn.dataset.confirm) { thumbs.delete(aid); await invoke('attachment_delete', { id: aid }); return toast('附件已删除'); }
    btn.dataset.confirm = '1';
    btn.outerHTML = '<button class="mini danger" data-act="d-att-del" data-confirm="1">确认删除</button>';
    return;
  }
}

// 点附件本身：用系统默认的软件打开
listEl.addEventListener('click', async (e) => {
  const a = e.target.closest('.att');
  if (!a || e.target.closest('button')) return;
  try { await invoke('attachment_open', { id: Number(a.dataset.aid), reveal: false }); } catch (err) { toast(String(err), true); }
});

async function addSubs(input, text) {
  const id = Number(input.closest('.detail').dataset.id);
  const texts = text.split(/\r?\n/).map((t) => t.replace(/^\s*([-*•·]|\d+[.、)])\s*/, '').trim()).filter(Boolean);
  if (!texts.length) return;
  input.value = '';
  state.focusSub = true;
  await invoke('sub_add', { itemId: id, texts, after: null });
}

async function commitSubEdit(input, cancel) {
  if (input.dataset.done) return;
  input.dataset.done = '1';
  const sid = state.subEdit;
  state.subEdit = null;
  const v = input.value.trim();
  if (!cancel && v && v !== input.defaultValue.trim()) {
    try { await invoke('sub_edit', { id: sid, text: v }); } catch (err) { toast(String(err), true); }
  }
  await renderList();
}

listEl.addEventListener('keydown', (e) => {
  const t = e.target;
  if (e.isComposing || e.keyCode === 229) return;
  if (t.classList.contains('sub-input')) {
    if (e.key === 'Enter') { e.preventDefault(); addSubs(t, t.value).catch((err) => toast(String(err), true)); }
    // 有字：Esc 先清空；空的再按 Esc 就收起详情（交给 main.js）
    else if (e.key === 'Escape' && t.value) { e.stopPropagation(); t.value = ''; }
  } else if (t.classList.contains('sub-edit')) {
    if (e.key === 'Enter') commitSubEdit(t, false);
    else if (e.key === 'Escape') { e.stopPropagation(); commitSubEdit(t, true); }
  }
});
listEl.addEventListener('focusout', (e) => {
  if (e.target.classList.contains('note-input')) saveNote().then(refresh).catch((err) => toast(String(err), true));
  else if (e.target.classList.contains('sub-edit')) commitSubEdit(e.target, false);
});
let noteTimer;
listEl.addEventListener('input', (e) => {
  if (!e.target.classList.contains('note-input')) return;
  clearTimeout(noteTimer);
  noteTimer = setTimeout(() => saveNote().catch(() => {}), 800);
});

// 粘贴：在子任务输入框里粘贴多行 → 多个子任务；详情开着时粘贴图片 → 存成附件
document.addEventListener('paste', async (e) => {
  const t = e.target;
  if (t.classList && t.classList.contains('sub-input')) {
    const text = e.clipboardData.getData('text');
    if (text.includes('\n')) { e.preventDefault(); return addSubs(t, text); }
    return;
  }
  if (state.detailId == null) return;
  const files = [...(e.clipboardData.files || [])].filter((f) => f.type.startsWith('image/'));
  if (!files.length) return;
  // 在别的输入框里粘贴文字的不管；有图片就当附件
  e.preventDefault();
  for (const f of files) {
    const buf = new Uint8Array(await f.arrayBuffer());
    let bin = '';
    for (let i = 0; i < buf.length; i += 0x8000) bin += String.fromCharCode.apply(null, buf.subarray(i, i + 0x8000));
    const ext = (f.type.split('/')[1] || 'png').replace('jpeg', 'jpg');
    const name = f.name && f.name !== 'image.png' ? f.name : null;
    try {
      await invoke('attach_image', { itemId: state.detailId, name: name || null, data: btoa(bin) });
      toast('截图已存成附件');
    } catch (err) { toast(String(err), true); }
    void ext;
  }
});

// 把文件拖进窗口：存成打开着的那条待办的附件
listen('tauri://drag-enter', () => { if (state.detailId != null) document.body.classList.add('dropping'); });
listen('tauri://drag-leave', () => document.body.classList.remove('dropping'));
listen('tauri://drag-drop', async (e) => {
  document.body.classList.remove('dropping');
  const paths = (e.payload && e.payload.paths) || [];
  if (!paths.length) return;
  if (state.detailId == null) return toast('先点一条待办的「详情」，再把文件拖进来', true);
  try {
    const got = await invoke('attach_paths', { itemId: state.detailId, paths });
    toast(`加了 ${got.length} 个附件`);
  } catch (err) { toast(String(err), true); }
});
