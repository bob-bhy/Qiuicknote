// 只在 CI 自检时运行：逐个调用后台命令、模拟在界面上操作，把结果报告给后台写入文件
(async () => {
  const { invoke } = window.__TAURI__.core;
  const withTimeout = (p, ms, name) =>
    Promise.race([p, new Promise((_, rej) => setTimeout(() => rej(new Error('超时：' + name)), ms))]);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  // 等够 ms 之后，再等主窗口的后台调用都回来（界面画完）。Mac 跑机慢，只靠固定等待会时好时坏
  const idle = () => !(window.__qnInflight > 0);
  const settle = async (ms) => {
    await sleep(ms);
    const end = Date.now() + 3000;
    for (let calm = 0; calm < 2 && Date.now() < end; ) {
      calm = idle() ? calm + 1 : 0;
      await sleep(30);
    }
  };
  // 一直等到 fn() 为真（最多 ms），返回最后一次的结果
  const until = async (fn, ms = 6000) => {
    const end = Date.now() + ms;
    for (;;) {
      let v;
      try { v = fn(); } catch (e) { v = null; }
      if (v || Date.now() > end) return v;
      await sleep(80);
    }
  };
  let on = false;
  try { on = await withTimeout(invoke('selftest_mode'), 15000, 'selftest_mode'); } catch (e) { return; }
  if (!on) return;
  const log = [];
  let ok = true;
  log.push('userAgent: ' + navigator.userAgent);
  // 等主窗口初始化完（和真实使用一样，界面出来以后才会记待办）
  for (let i = 0; i < 75 && !window.__qnReady; i++) await sleep(200);
  log.push(window.__qnReady ? '主窗口已就绪' : '✗ 主窗口 15 秒内没有初始化完');
  if (!window.__qnReady) ok = false;
  const step = async (name, fn) => {
    const t = Date.now();
    invoke('selftest_step', { log: log.join('\n') + '\n… 正在：' + name }).catch(() => {});
    try {
      const r = await withTimeout(fn(), 20000, name);
      log.push(`✓ ${name} ${Date.now() - t}ms ${r ?? ''}`);
    } catch (e) {
      ok = false;
      log.push(`✗ ${name}: ${e}${window.__qnStage ? `（做到：${window.__qnStage}）` : ''}`);
    }
    window.__qnStage = '';
  };
  await settle(800);
  const press = (el, key) => el.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
  const items = (view) => invoke('list_items', { view, category: null, query: null });
  const state_view = () => { const a = document.querySelector('#side .nav.active'); return a ? a.dataset.view : ''; };

  await step('ping_async', () => invoke('ping_async'));
  await step('ping_sync', () => invoke('ping_sync'));
  await step('get_settings', async () => (await invoke('get_settings')).hotkey);
  await step('counts', async () => JSON.stringify(await invoke('counts')));
  await step('preview_item', async () => {
    const p = await invoke('preview_item', { raw: '提醒我 L-SLA-261126-FT 得发货了', onDate: null });
    if (p.kind !== 'none') throw new Error('没写时间应该放进待安排，实际：' + JSON.stringify(p));
    return 'later';
  });
  await step('没写时间 → 待安排', async () => {
    const it = await invoke('add_item', { raw: '提醒我 L-SLA-261126-FT 得发货了' });
    if (!(await items('later')).some((i) => i.id === it.id)) throw new Error('待安排里没有');
    return it.kind;
  });
  // 模拟在主窗口输入框里记一条、按回车：应该跳到「未来」并高亮这条
  await step('输入框回车 → 跳到未来', async () => {
    const q = document.getElementById('quick');
    q.value = '明天下午3点 AE-HPC 跟进';
    press(q, 'Enter');
    await settle(1500);
    await until(() => { const a = document.querySelector('#side .nav.active'); return a && a.dataset.view === 'upcoming' && [...document.querySelectorAll('#list .item')].some((e) => e.textContent.includes('AE-HPC')); });
    const active = document.querySelector('#side .nav.active');
    if (!active || active.dataset.view !== 'upcoming') throw new Error('没有跳到未来，当前：' + (active && active.textContent));
    const el = [...document.querySelectorAll('#list .item')].find((e) => e.textContent.includes('AE-HPC'));
    if (!el) throw new Error('列表里没有刚记的');
    return '高亮：' + el.classList.contains('flash');
  });
  let id = null;
  await step('点标题直接改', async () => {
    const el = [...document.querySelectorAll('#list .item')].find((e) => e.textContent.includes('AE-HPC'));
    id = Number(el.dataset.id);
    el.querySelector('.title').click();
    await settle(300);
    const inp = document.querySelector('#list .title-input');
    if (!inp) throw new Error('没有出现输入框');
    inp.value = 'AE-HPC 跟进报价';
    press(inp, 'Enter');
    await settle(600);
    const it = (await items('upcoming')).find((i) => i.id === id);
    if (it.title !== 'AE-HPC 跟进报价') throw new Error('标题没改成：' + it.title);
    return it.title;
  });
  await step('双击这一行空白处改标题', async () => {
    let el = document.querySelector(`#list .item[data-id="${id}"]`);
    // 双击在行的空白处（meta 那一行右边），不是标题上
    el.querySelector('.body').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    let inp;
    for (let i = 0; i < 15 && !(inp = document.querySelector('#list .title-input')); i++) await settle(100);
    if (!inp) throw new Error('双击后没有出现输入框');
    inp.value = 'AE-HPC 跟进报价单';
    press(inp, 'Enter');
    await settle(600);
    let it = (await items('upcoming')).find((i) => i.id === id);
    if (it.title !== 'AE-HPC 跟进报价单') throw new Error('标题没改成：' + it.title);
    // 双击按钮不应该进入改标题
    el = document.querySelector(`#list .item[data-id="${id}"]`);
    el.querySelector('.acts [data-act="d-open"]').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    await settle(200);
    if (document.querySelector('#list .title-input')) throw new Error('双击按钮也进了改标题');
    await invoke('rename_item', { id, title: 'AE-HPC 跟进报价' });
    await settle(300);
    return it.title;
  });
  await step('toggle_pin', async () => {
    if (!(await invoke('toggle_pin', { id }))) throw new Error('没能置顶');
    if (!(await items('today')).some((i) => i.id === id)) throw new Error('置顶的没出现在今天');
    return 'pinned';
  });
  await step('list_range', async () => {
    const d = new Date();
    const l = await invoke('list_range', { start: ymd(d), end: ymd(new Date(d.getTime() + 3 * 86400000)) });
    if (!l.some((i) => i.id === id)) throw new Error('日历里没有刚记的');
    return l.length;
  });
  await step('分类增删改', async () => {
    let c = await invoke('add_category', { name: '测试分类' });
    if (!c.includes('测试分类')) throw new Error('没加上');
    c = await invoke('rename_category', { old: '测试分类', new: '测试2' });
    if (!c.includes('测试2')) throw new Error('没改名');
    c = await invoke('delete_category', { name: '测试2' });
    if (c.includes('测试2')) throw new Error('没删掉');
    await settle(500);
    return c.join('、');
  });
  await step('sidebar', async () => {
    const n = document.querySelectorAll('#side .nav').length;
    if (!n) throw new Error('左栏是空的');
    return n;
  });
  await step('设置页', async () => {
    document.querySelector('#side .nav[data-view="settings"]').click();
    await settle(600);
    await until(() => document.querySelector('#list .settings #s-model'));
    if (!document.querySelector('#list .settings #s-model')) throw new Error('设置页没显示');
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(600);
    return 'ok';
  });
  await step('回顾页', async () => {
    document.querySelector('#side [data-view="review"]').click();
    await settle(800);
    const cells = document.querySelectorAll('#list .heat.big .hc[data-d]').length;
    if (!cells) throw new Error('热力图没显示');
    if (document.querySelectorAll('#list .review-card').length !== 1 || document.querySelector('#list .tiles, #list .adv-week')) throw new Error('回顾页应该只有一份回顾');
    if (document.querySelectorAll('#list .rv-tile').length < 4) throw new Error('回顾里的数字不对');
    const s = await invoke('stats', { start: ymd(new Date()) });
    if (!s.recorded_today || s.streak < 1) throw new Error('今天记过了，连续天数应该至少 1：' + JSON.stringify(s));
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(600);
    return `${cells} 格，连续 ${s.streak} 天`;
  });
  await step('打勾完成 → 撤销', async () => {
    const el = await until(() => document.querySelector('#list .item:not(.done)'));
    if (!el) throw new Error('今天没有可完成的');
    const cid = Number(el.dataset.id);
    el.querySelector('.check').click();
    await settle(1400);
    const t = document.getElementById('toast');
    if (t.classList.contains('hidden') || !t.textContent.includes('今天')) throw new Error('没有完成提示：' + t.textContent);
    if (!(await items('done')).some((i) => i.id === cid)) throw new Error('没有完成');
    const cheer = !!document.querySelector('#list .empty.cheer');
    t.querySelector('.toast-btn').click();
    await settle(900);
    if ((await items('done')).some((i) => i.id === cid)) throw new Error('撤销后还是完成状态');
    if (!document.querySelector(`#list .item[data-id="${cid}"]`)) throw new Error('撤销后列表里没有');
    return (cheer ? '清空庆祝 ✓ ' : '') + t.textContent;
  });
  // ---------- 周计划 ----------
  const wk = () => invoke('plan_week', { week: null });
  const sec0 = () => document.querySelector('#list .psec');
  await step('周计划页', async () => {
    document.querySelector('#side .nav[data-view="plan"]').click();
    await settle(800);
    await until(() => document.querySelectorAll('#list .psec').length === 4);
    const n = document.querySelectorAll('#list .psec').length;
    if (n !== 4) throw new Error('应该有 4 栏，实际 ' + n);
    if (document.querySelector('#head h1').textContent !== '本周计划') throw new Error('标题不对：' + document.querySelector('#head h1').textContent);
    return [...document.querySelectorAll('#list .psec .nm')].map((e) => e.textContent).join('、');
  });
  await step('加一行 → 回车接着写', async () => {
    sec0().querySelector('[data-act="plan-add"]').click();
    await settle(500);
    let inp = sec0().querySelector('.plan-input');
    if (!inp || document.activeElement !== inp) throw new Error('没有出现输入框或没有自动聚焦');
    inp.value = 'JO-PINE 跟进报价';
    press(inp, 'Enter');
    await settle(900);
    inp = sec0().querySelector('.plan-input[data-new]');
    if (!inp || document.activeElement !== inp) throw new Error('回车后没有接着出现新的一行');
    inp.value = 'GB-LC 寄样品';
    press(inp, 'Enter');
    await settle(900);
    press(sec0().querySelector('.plan-input'), 'Escape');
    await settle(600);
    if (sec0().querySelector('.plan-input')) throw new Error('Esc 后输入框还在');
    const w = await wk();
    const t = w.lines.filter((l) => l.section === w.sections[0]).map((l) => l.text);
    if (t.join('|') !== 'JO-PINE 跟进报价|GB-LC 寄样品') throw new Error('内容不对：' + t.join('|'));
    return t.join('、');
  });
  await step('粘贴 Excel 一列', async () => {
    const s2 = () => document.querySelectorAll('#list .psec')[2];
    s2().querySelector('[data-act="plan-add"]').click();
    await settle(500);
    const inp = s2().querySelector('.plan-input');
    const dt = new DataTransfer();
    dt.setData('text/plain', 'W2-ES-NORV-261019-JNP\r\nL-SLA-261126-FT\t2台\r\n\r\nIL-SLA\r\n');
    inp.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
    await settle(1000);
    press(document.querySelector('#list .plan-input'), 'Escape');
    await settle(500);
    const w = await wk();
    const t = w.lines.filter((l) => l.section === w.sections[2]).map((l) => l.text);
    if (t.join('|') !== 'W2-ES-NORV-261019-JNP|L-SLA-261126-FT 2台|IL-SLA') throw new Error('粘贴结果不对：' + t.join('|'));
    return t.length + ' 行';
  });
  await step('点一下改字', async () => {
    sec0().querySelector('.pl[data-id] .tx').click();
    await settle(500);
    const inp = sec0().querySelector('.plan-input[data-id]');
    if (!inp) throw new Error('没有出现输入框');
    inp.value = 'JO-PINE 跟进报价（周三前）';
    press(inp, 'Escape');
    await settle(500);
    sec0().querySelector('.pl[data-id] .tx').click();
    await settle(500);
    const inp2 = sec0().querySelector('.plan-input[data-id]');
    inp2.value = 'JO-PINE 跟进报价（周三前）';
    // 「点别处」：CI 上过了 9 点会弹出今日简报、周一定计划的提醒窗口抢走焦点，blur() 就不会触发，直接发 focusout
    inp2.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
    await settle(900);
    const w = await wk();
    if (w.lines[0].text !== 'JO-PINE 跟进报价（周三前）') throw new Error('没改成：' + w.lines[0].text);
    return w.lines[0].text;
  });
  await step('打勾划掉 → 撤销', async () => {
    const el = sec0().querySelector('.pl[data-id]');
    const lid = Number(el.dataset.id);
    el.querySelector('.ck').click();
    await settle(1000);
    if (!(await wk()).lines.find((l) => l.id === lid).done) throw new Error('没有划掉');
    if (!sec0().querySelector(`.pl.done[data-id="${lid}"]`)) throw new Error('划掉后不见了（应该还在，只是划掉）');
    const c = await invoke('counts');
    if (c.plan_done !== 1 || c.plan_total !== 5) throw new Error('左栏进度不对：' + c.plan_done + '/' + c.plan_total);
    document.querySelector('#toast .toast-btn').click();
    await settle(900);
    if ((await wk()).lines.find((l) => l.id === lid).done) throw new Error('撤销后还是划掉的');
    return `左栏 ${c.plan_done} / ${c.plan_total}`;
  });
  await step('某一行设提醒 → 在待办里完成也划掉', async () => {
    const w = await wk();
    const l = w.lines.find((x) => x.text.startsWith('GB-LC'));
    const d = new Date(Date.now() + 86400000);
    const due = `${ymd(d)} 10:00:00`;
    await invoke('plan_set_remind', { id: l.id, dueAt: due });
    await settle(600);
    const l2 = (await wk()).lines.find((x) => x.id === l.id);
    if (l2.remind_at !== due) throw new Error('提醒时间不对：' + l2.remind_at);
    if (!document.querySelector(`#list .pl[data-id="${l.id}"] .tag`)) throw new Error('这一行上没显示提醒');
    const it = (await items('upcoming')).find((i) => i.id === l2.item_id);
    if (!it || it.title !== 'GB-LC 寄样品') throw new Error('待办里没有这条提醒');
    await invoke('complete_item', { id: it.id });
    await settle(600);
    if (!(await wk()).lines.find((x) => x.id === l.id).done) throw new Error('完成待办后，计划里这一行没划掉');
    return '已同步';
  });
  await step('相关待办', async () => {
    await invoke('add_item', { raw: '明天 IL-SLA 跟进合同' });
    await settle(900);
    const tag = [...document.querySelectorAll('#list .tag[data-act="plan-related"]')].find((e) => e.dataset.code === 'IL-SLA');
    if (!tag) throw new Error('IL-SLA 那一行没显示相关待办');
    return tag.textContent.trim();
  });
  await step('点铃铛设提醒', async () => {
    const el = [...document.querySelectorAll('#list .pl[data-id]')].find((e) => e.textContent.includes('IL-SLA'));
    const lid = Number(el.dataset.id);
    el.querySelector('.pacts [data-act="plan-remind"]').click();
    await settle(500);
    const f = document.querySelector('#list .plan-remind');
    if (!f) throw new Error('没有出现设提醒的框');
    [...f.querySelectorAll('[data-act="plan-qt"]')].find((b) => b.textContent === '明天 9:00').click();
    f.querySelector('[data-act="plan-remind-save"]').click();
    await settle(800);
    const l = (await wk()).lines.find((x) => x.id === lid);
    if (!l.remind_at || !l.remind_at.endsWith('09:00:00')) throw new Error('没设上：' + l.remind_at);
    if (document.querySelector('#list .plan-remind')) throw new Error('设好后框没关');
    return l.remind_at;
  });
  await step('翻到下一周', async () => {
    document.querySelector('#head [data-act="plan-next"]').click();
    await settle(700);
    if (document.querySelector('#head h1').textContent !== '下周计划') throw new Error('标题不对：' + document.querySelector('#head h1').textContent);
    if (document.querySelector('#list .pl[data-id]')) throw new Error('下周应该是空的');
    document.querySelector('#head [data-act="plan-this"]').click();
    await settle(700);
    if (document.querySelectorAll('#list .pl[data-id]').length !== 5) throw new Error('回到本周后行数不对');
    return 'ok';
  });
  await step('栏目增删改', async () => {
    let c = await invoke('plan_section_add', { name: '测试栏' });
    if (!c.includes('测试栏')) throw new Error('没加上');
    c = await invoke('plan_section_rename', { old: '测试栏', new: '测试栏2' });
    if (!c.includes('测试栏2')) throw new Error('没改名');
    c = await invoke('plan_section_delete', { name: '测试栏2' });
    if (c.includes('测试栏2')) throw new Error('没删掉');
    await invoke('plan_prompts');
    await settle(400);
    return c.join('、');
  });
  await step('设置页里的周计划', async () => {
    document.querySelector('#side .nav[data-view="settings"]').click();
    await settle(600);
    const n = document.querySelectorAll('#list .settings [data-psec]').length;
    if (n !== 4) throw new Error('设置里栏目数不对：' + n);
    if (!document.getElementById('s-plan-mon')) throw new Error('没有周一提醒开关');
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(600);
    return n + ' 栏';
  });
  // ---------- AI 助手（CI 里没有 AI Key，测本地规则这条路） ----------
  await step('今日简报', async () => {
    // 上一遍自检可能展开过，软件会记住；先恢复成默认的收起
    localStorage.removeItem('brief-open');
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(900);
    const card = document.querySelector('#list .brief');
    if (!card) throw new Error('「今天」页没有简报');
    const b = await invoke('daily_brief');
    if (!b.text || b.text.length < 4) throw new Error('简报是空的');
    await invoke('brief_alert');
    return b.text.slice(0, 40);
  });
  await step('拖延提醒 → 放进待安排', async () => {
    const it = await invoke('add_item', { raw: '今天 23:00 更新 CRM 客户资料' });
    for (let i = 0; i < 3; i++) await invoke('snooze_item', { id: it.id, mode: 'tomorrow' });
    await settle(900);
    // 简报平时收成一行：点一下展开才有提醒
    const mini = document.querySelector('#list [data-act="brief-show"]');
    if (!mini || !mini.textContent.includes('拖着的')) throw new Error('收起的简报没写有几件拖着的');
    mini.click();
    await settle(600);
    const row = [...document.querySelectorAll('#list .nudge.postponed')].find((e) => e.textContent.includes('CRM'));
    if (!row) throw new Error('推了 3 次，简报里没有提醒');
    row.querySelector('[data-act="nudge-someday"]').click();
    await settle(900);
    if (!(await items('later')).some((i) => i.id === it.id)) throw new Error('没有放进待安排');
    if ([...document.querySelectorAll('#list .nudge.postponed')].some((e) => e.textContent.includes('CRM'))) throw new Error('放进待安排后提醒还在');
    return row.querySelector('.nd-t').textContent;
  });
  await step('起草周计划（没设置 AI 按待办列）', async () => {
    await invoke('add_item', { raw: '今天 22:00 SG-DLX-261120-RK 发货' });
    document.querySelector('#side .nav[data-view="plan"]').click();
    await settle(800);
    const before = (await wk()).lines.length;
    document.querySelector('#head [data-act="plan-draft"]').click();
    await settle(1200);
    const panel = document.querySelector('#list .draft');
    if (!panel || panel.classList.contains('loading')) throw new Error('没有出现起草结果');
    const rows = panel.querySelectorAll('.draft-row input');
    if (!rows.length) throw new Error('应该列出这周要做的待办：' + panel.textContent.trim().slice(0, 80));
    panel.querySelector('[data-act="draft-add"]').click();
    await settle(900);
    const w = await wk();
    if (w.lines.length !== before + rows.length) throw new Error(`加进去的行数不对：${before} → ${w.lines.length}`);
    if (!w.lines.some((l) => l.text.includes('SG-DLX-261120-RK') && l.section === '待发货')) throw new Error('发货的没放进「待发货」');
    if (document.querySelector('#list .draft')) throw new Error('加完后面板没关');
    return `加了 ${rows.length} 项`;
  });
  await step('设置里的 AI 助手', async () => {
    document.querySelector('#side .nav[data-view="settings"]').click();
    await settle(600);
    if (!document.getElementById('s-brief') || !document.getElementById('s-stale')) throw new Error('没有简报、拖延提醒的设置');
    const s = await invoke('get_settings');
    if (s.brief_on !== true || s.stale_days !== 7) throw new Error('默认值不对：' + s.brief_on + ' ' + s.stale_days);
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(600);
    return 'ok';
  });
  // ---------- 一句话改待办、随口问（同样走本地规则） ----------
  await step('判断是新记、要改还是在问', async () => {
    const cases = [['下周三给 GB-LC 报价', 'new'], ['把 IL-SLA 的跟进改到周五', 'edit'], ['GB-LC 最近我都做了什么', 'ask'], ['问一下 GB-LC 要几台？', 'new']];
    for (const [raw, want] of cases) {
      const got = await invoke('input_intent', { raw });
      if (got !== want) throw new Error(`「${raw}」应该是 ${want}，实际 ${got}`);
    }
    return cases.length + ' 句';
  });
  const dayAfter = (n, hm) => { const d = new Date(); d.setDate(d.getDate() + n); return `${ymd(d)} ${hm}:00`; };
  await step('一句话改待办 → 确认 → 撤销', async () => {
    const it = await invoke('add_item', { raw: '后天上午10点 跟进 QA-TEST' });
    const q = document.getElementById('quick');
    q.value = '把 QA-TEST 的跟进改到大后天';
    press(q, 'Enter');
    await settle(1200);
    const row = document.querySelector('#ask-box .ap-row');
    if (!row || !row.textContent.includes('QA-TEST')) throw new Error('没有列出要改的待办：' + document.getElementById('ask-box').textContent.trim().slice(0, 80));
    press(q, 'Enter');
    await settle(900);
    const after = (await items('all')).find((i) => i.id === it.id);
    if (after.due_at !== dayAfter(3, '10:00')) throw new Error('时间没改对：' + after.due_at);
    if (document.querySelector('#ask-box .ask-panel')) throw new Error('改完面板没关');
    const undo = document.querySelector('#toast .toast-btn');
    if (!undo) throw new Error('提示里没有撤销');
    undo.click();
    await settle(900);
    const back = (await items('all')).find((i) => i.id === it.id);
    if (back.due_at !== dayAfter(2, '10:00')) throw new Error('撤销后时间不对：' + back.due_at);
    return `${row.querySelector('.ap-ch').textContent.trim()}`;
  });
  await step('随口问', async () => {
    const q = document.getElementById('quick');
    q.value = 'QA-TEST 最近我都做了什么';
    press(q, 'Enter');
    await settle(1200);
    const ans = document.querySelector('#ask-box .ap-ans');
    if (!ans || !ans.textContent.includes('QA-TEST')) throw new Error('没有回答：' + document.getElementById('ask-box').textContent.trim().slice(0, 80));
    if (!document.querySelector('#ask-box .ap-it')) throw new Error('回答下面没有列出相关待办');
    document.querySelector('#ask-box [data-aa="close"]').click();
    await settle(300);
    if (document.querySelector('#ask-box .ask-panel')) throw new Error('关不掉');
    return ans.textContent.slice(0, 40);
  });
  // ---------- 语音记一条（自测时没有麦克风，用一段假的声音；CI 里没有 Key，测提示） ----------
  await step('语音：录一段 → 16kHz WAV', async () => {
    await Voice.start();
    await settle(700);
    const b64 = Voice.stop();
    const bin = atob(b64);
    if (bin.slice(0, 4) !== 'RIFF' || bin.slice(8, 12) !== 'WAVE') throw new Error('不是 WAV');
    const rate = bin.charCodeAt(24) | (bin.charCodeAt(25) << 8) | (bin.charCodeAt(26) << 16);
    if (rate !== 16000) throw new Error('采样率不对：' + rate);
    const secs = (bin.length - 44) / 32000;
    if (secs < 0.5 || secs > 1.5) throw new Error('长度不对：' + secs);
    return secs.toFixed(1) + ' 秒';
  });
  await step('语音：没设置能转文字的 AI 时提示', async () => {
    const who = await invoke('voice_ready');
    if (who) return '用 ' + who;
    document.getElementById('mic').click();
    await settle(600);
    const pv = document.getElementById('preview');
    if (!pv.classList.contains('err') || !pv.textContent.includes('DeepSeek')) throw new Error('没有提示：' + pv.textContent);
    let msg = '';
    try { await invoke('transcribe', { audio: 'UklGRg==' }); } catch (e) { msg = String(e); }
    if (!msg.includes('Key')) throw new Error('后台没有提示要填 Key：' + msg);
    document.getElementById('quick').value = '';
    pv.innerHTML = '';
    pv.classList.remove('err');
    return 'ok';
  });
  // ---------- 0.8.0：重复待办、稍后提醒、备份 ----------
  await step('重复待办：完成后排好下一次，撤销就删掉', async () => {
    const pv = await invoke('preview_item', { raw: '每月 5 号对账', onDate: null });
    if (pv.repeat !== '每月 5 号') throw new Error('预览没认出重复：' + JSON.stringify(pv));
    const it = await invoke('add_item', { raw: '每月 5 号对账', onDate: null });
    if (it.repeat !== 'monthly:5' || !it.due_at.slice(8, 10).startsWith('05')) throw new Error('没认出每月 5 号：' + JSON.stringify(it));
    const next = await invoke('complete_item', { id: it.id });
    if (!next || next.repeat !== 'monthly:5' || next.due_at <= it.due_at) throw new Error('没排下一次：' + JSON.stringify(next));
    await invoke('reopen_item', { id: it.id });
    if ((await items('all')).some((i) => i.id === next.id)) throw new Error('撤销后下一次还在');
    await invoke('update_item', { id: it.id, title: it.title, category: '', kind: 'remind', dueAt: it.due_at, repeat: '' });
    return `${it.due_at} → ${next.due_at}`;
  });
  await step('提醒稍后再说', async () => {
    const it = await invoke('add_item', { raw: '10分钟后给 IL-SLA 回电话', onDate: null });
    await invoke('snooze_item', { id: it.id, mode: 'min:30' });
    const d = new Date(Date.now() + 2 * 86400e3);
    await invoke('snooze_item', { id: it.id, mode: `at:${ymd(d)} 14:00` });
    const got = (await items('all')).find((i) => i.id === it.id);
    if (got.next_remind_at !== `${ymd(d)} 14:00:00`) throw new Error('没改到后天 14:00：' + JSON.stringify(got));
    let err = '';
    try { await invoke('snooze_item', { id: it.id, mode: 'at:2000-01-01 09:00' }); } catch (e) { err = String(e); }
    if (!err) throw new Error('过去的时间应该不行');
    return 'ok';
  });
  await step('备份：每天自动一份、手动备份、恢复', async () => {
    let b = await invoke('backup_state');
    for (let i = 0; i < 20 && !b.list.length; i++) { await settle(500); b = await invoke('backup_state'); }
    if (!b.list.some((x) => x.kind === 'auto')) throw new Error('没有自动备份：' + JSON.stringify(b));
    const before = (await items('all')).length;
    const m = await invoke('backup_now');
    await invoke('add_item', { raw: '恢复以后这条应该没有', onDate: null });
    const msg = await invoke('backup_restore', { path: m.path });
    const after = await items('all');
    if (after.length !== before || after.some((i) => i.raw === '恢复以后这条应该没有')) throw new Error('恢复得不对：' + msg);
    b = await invoke('backup_state');
    if (!b.list.some((x) => x.kind === 'before')) throw new Error('恢复前没有自动备份');
    return `${b.list.length} 份 · ${msg}`;
  });
  await step('设置页：备份和开机启动', async () => {
    document.querySelector('#side .nav[data-view="settings"]').click();
    const shown = () => document.querySelector('#s-backup .bk-row') && document.querySelector('#s-auto-state') && document.querySelector('#s-auto-state').textContent;
    for (let i = 0; i < 25 && !shown(); i++) await settle(200);
    if (!document.querySelector('#s-backup .bk-row')) throw new Error('备份列表没显示');
    if (!document.querySelector('#s-auto-state').textContent) throw new Error('开机启动状态没显示');
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(600);
    return document.querySelector('#s-backup') ? '' : 'ok';
  });
  // ---------- 0.9.0：备注、子任务、附件 ----------
  await step('详情：备注、子任务、粘贴截图', async () => {
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(600);
    const it = await invoke('add_item', { raw: '今天下午4点给 GB-LC 报价', onDate: null });
    document.querySelector('#side .nav[data-view="all"]').click();
    await settle(800);
    const row = () => document.querySelector(`#list .item[data-id="${it.id}"]`);
    row().querySelector('[data-act="d-open"]').click();
    await settle(800);
    const ta = row().querySelector('.note-input');
    if (!ta) throw new Error('详情没展开');
    ta.focus();
    ta.value = '联系人：王总 138xxxx';
    ta.dispatchEvent(new Event('input', { bubbles: true }));
    ta.blur();
    await settle(800);
    let si = row().querySelector('.sub-input');
    si.focus();
    si.value = '问清楚数量';
    press(si, 'Enter');
    await settle(800);
    // Mac 跑机慢：等列表画完、焦点回到新的输入框
    await until(() => row() && document.activeElement === row().querySelector('.sub-input'));
    si = row().querySelector('.sub-input');
    if (document.activeElement !== si) throw new Error('回车后输入框没留着焦点');
    si.value = '找 H3C 拿底价';
    press(si, 'Enter');
    await settle(800);
    row().querySelector('.sub [data-act="d-sub-toggle"]').click();
    await settle(800);
    const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
    await invoke('attach_image', { itemId: it.id, name: null, data: png });
    await settle(1000);
    const d = await invoke('item_detail', { id: it.id });
    if (d.item.note !== '联系人：王总 138xxxx') throw new Error('备注没存上：' + d.item.note);
    if (d.subtasks.length !== 2 || !d.subtasks[0].done) throw new Error('子任务不对：' + JSON.stringify(d.subtasks));
    if (d.attachments.length !== 1 || !d.attachments[0].image) throw new Error('附件不对');
    if (!row().querySelector('.att img[src^="data:image"]')) throw new Error('缩略图没显示');
    const chips = row().querySelector('.meta').textContent;
    if (!chips.includes('1/2')) throw new Error('列表上没显示子任务进度：' + chips);
    await invoke('delete_item', { id: it.id });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(600);
    return chips.replace(/\s+/g, ' ').trim();
  });
  // ---------- 0.10.0：全局搜索、今日聚焦、周 / 月回顾 ----------
  await step('全局搜索：备注、子任务、已完成、周计划', async () => {
    const a = await invoke('add_item', { raw: '明天给 ZX-QT 发合同', onDate: null });
    await invoke('set_note', { id: a.id, note: '合同模板在共享盘，找法务 KQ-77 确认' });
    const b = await invoke('add_item', { raw: '整理样品清单', onDate: null });
    await invoke('sub_add', { itemId: b.id, texts: ['问 ZX-QT 要地址'], after: null });
    const c = await invoke('add_item', { raw: 'ZX-QT 报价', onDate: null });
    await invoke('complete_item', { id: c.id });
    const wk = await invoke('plan_week', { week: null });
    await invoke('plan_add', { week: wk.week, section: wk.sections[0], texts: ['ZX-QT 跟进合同'], after: null });
    const q = document.getElementById('search');
    q.value = 'zx-qt';
    q.dispatchEvent(new Event('input', { bubbles: true }));
    await settle(1200);
    const secs = [...document.querySelectorAll('#list .sec')].map((e) => e.textContent).join(' ');
    if (!secs.includes('没完成') || !secs.includes('已完成') || !secs.includes('周计划')) throw new Error('分组不对：' + secs);
    if (document.querySelectorAll('#list .item').length !== 3) throw new Error('应该找到 3 条待办');
    if (!document.querySelector('#list .item .found')) throw new Error('没显示在子任务里找到');
    if (!document.querySelector('#list mark')) throw new Error('没标出找到的词');
    q.value = 'KQ-77 共享盘';
    q.dispatchEvent(new Event('input', { bubbles: true }));
    await settle(1200);
    const found = document.querySelector('#list .item .found');
    if (document.querySelectorAll('#list .item').length !== 1 || !found || !found.textContent.startsWith('备注')) throw new Error('两个词都在备注里应该找到 1 条');
    q.value = '合同';
    q.dispatchEvent(new Event('input', { bubbles: true }));
    await settle(1200);
    document.querySelector('#list .s-pl').click();
    await settle(1200);
    const active = document.querySelector('#side .nav.active');
    if (!active || active.dataset.view !== 'plan') throw new Error('点周计划没跳过去');
    for (const it of [a, b, c]) await invoke('delete_item', { id: it.id });
    return 'ok';
  });
  await step('今日聚焦：挑一件、换一件、做完', async () => {
    const it = await invoke('add_item', { raw: '今天 23:59 前给 RT-NV 付尾款', onDate: null });
    document.querySelector('#side .nav[data-view="today"]').click();
    // Mac 的测试机慢：今日聚焦要等后台挑好才画出来，多等一会
    let card = null;
    for (let i = 0; i < 25 && !card; i++) {
      await settle(400);
      card = document.querySelector('#list .focus');
    }
    if (!card) throw new Error('今天页没有今日聚焦');
    const focusT = () => (card && card.querySelector('.fc-t') ? card.querySelector('.fc-t').textContent : '');
    if (!focusT().includes('RT-NV')) {
      // 前面的步骤可能留下了更急的事：换到它为止
      for (let i = 0; i < 8 && card && !focusT().includes('RT-NV') && card.querySelector('[data-act="focus-skip"]'); i++) {
        card.querySelector('[data-act="focus-skip"]').click();
        await settle(900);
        card = document.querySelector('#list .focus');
      }
    }
    if (!focusT().includes('RT-NV')) throw new Error('没挑到今天截止的付尾款：' + card.textContent);
    if (!card.querySelector('.fc-why').textContent.includes('前要完成')) throw new Error('理由不对：' + card.querySelector('.fc-why').textContent);
    card.querySelector('[data-act="focus-done"]').click();
    await settle(1600);
    card = document.querySelector('#list .focus');
    if (!card || !card.classList.contains('done')) throw new Error('做完以后没有显示做完了');
    card.querySelector('[data-act="focus-next"]').click();
    await settle(1000);
    card = document.querySelector('#list .focus');
    if (!card || card.classList.contains('done')) throw new Error('再挑一件没反应');
    await invoke('reopen_item', { id: it.id });
    await invoke('delete_item', { id: it.id });
    return card.querySelector('.fc-t') ? card.querySelector('.fc-t').textContent : '没有别的急事';
  });
  await step('回顾：本周、本月、往前翻', async () => {
    document.querySelector('#side [data-view="review"]').click();
    await settle(1000);
    const card = () => document.querySelector('#list .review-card');
    if (!card()) throw new Error('回顾页没有周回顾');
    if (!card().querySelector('.rv-sum p').textContent) throw new Error('没有总结');
    card().querySelector('[data-act="rev-kind"][data-kind="month"]').click();
    await settle(800);
    if (!card().querySelector('h3').textContent.includes('本月')) throw new Error('没切到本月：' + card().querySelector('h3').textContent);
    card().querySelector('[data-act="rev-go"]').click();
    await settle(800);
    if (!card().querySelector('h3').textContent.includes('上月')) throw new Error('没翻到上月');
    const r = await invoke('period_review', { period: 'week:' + ymd(new Date()) });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(600);
    return `本周记了 ${r.created} 条，完成 ${r.done} 件`;
  });
  // ---------- 0.11.0：拖动、键盘、进度环 ----------
  await step('拖到左边栏「今天」、日历上的一天', async () => {
    const it = await invoke('add_item', { raw: '明天下午3点 DR-AG 回访', onDate: null });
    document.querySelector('#side .nav[data-view="upcoming"]').click();
    await settle(900);
    // 传进来的是「怎么找」，页面随时可能重画，每次都现找
    const dragTo = async (elOf, targetOf) => {
      if (!elOf() || !targetOf()) throw new Error('要拖的东西或放下的地方不在页面上');
      // 窗口小的时候格子可能在下面看不到的地方，先滚过去
      targetOf().scrollIntoView({ block: 'center' });
      await settle(250);
      const el = elOf();
      const target = targetOf();
      if (!el || !target) throw new Error('页面刚重画过，要拖的东西不在了');
      const a = el.getBoundingClientRect();
      const b = target.getBoundingClientRect();
      const hit = document.elementFromPoint(b.left + 30, b.top + b.height / 2);
      if (!hit || !target.contains(hit)) throw new Error(`放下的位置被挡住了：${hit ? hit.className : '窗口外'}（${Math.round(b.left)},${Math.round(b.top)} / ${innerWidth}×${innerHeight}）`);
      const opt = (x, y) => ({ bubbles: true, clientX: x, clientY: y, button: 0, pointerType: 'mouse' });
      el.dispatchEvent(new PointerEvent('pointerdown', opt(a.left + Math.min(60, a.width / 2), a.top + Math.min(14, a.height / 2))));
      for (let i = 1; i <= 6; i++) {
        const x0 = a.left + Math.min(60, a.width / 2);
        const y0 = a.top + Math.min(14, a.height / 2);
        window.dispatchEvent(new PointerEvent('pointermove', opt(x0 + ((b.left + 30 - x0) * i) / 6, y0 + ((b.top + b.height / 2 - y0) * i) / 6)));
        await settle(30);
      }
      window.dispatchEvent(new PointerEvent('pointerup', opt(b.left + 30, b.top + b.height / 2)));
      await settle(900);
    };
    const row = () => document.querySelector(`#list .item[data-id="${it.id}"] .title`);
    await dragTo(row, () => document.querySelector('#side .nav[data-view="today"]'));
    let got = (await invoke('list_items', { view: 'today', category: null, query: null })).find((i) => i.id === it.id);
    if (!got) throw new Error('拖到今天没生效');
    document.querySelector('#side .nav[data-view="calendar"]').click();
    await settle(900);
    const d = new Date(Date.now() + 3 * 86400e3);
    let cell = document.querySelector(`.cal-day[data-date="${ymd(d)}"]`);
    if (!cell) { document.querySelector('[data-act="cal-next"]').click(); await settle(700); cell = document.querySelector(`.cal-day[data-date="${ymd(d)}"]`); }
    // 从「全部待办」拖不到日历，这里直接用后台命令把它放到那天，再在日历上拖到下一天
    await invoke('move_item', { id: it.id, to: 'date:' + ymd(d) });
    // 等日历按新数据重画完（改完后台会通知刷新，慢的电脑上要等一会儿），再拿格子
    const chipOf = () => document.querySelector(`.cal-day .chip[data-id="${it.id}"]`);
    for (let i = 0; i < 20 && !chipOf(); i++) await settle(200);
    await settle(800);
    if (!chipOf()) throw new Error('日历上没有这一条');
    const d2 = new Date(d.getTime() + 86400e3);
    const cell2 = document.querySelector(`.cal-day[data-date="${ymd(d2)}"]`);
    if (cell2) {
      // 拖的过程中页面正好重画的话这一下会落空，再拖一次
      let err = null;
      for (let t = 0; t < 3; t++) {
        try { await dragTo(chipOf, () => document.querySelector(`.cal-day[data-date="${ymd(d2)}"]`)); err = null; } catch (e) { err = e; }
        got = (await invoke('list_items', { view: 'all', category: null, query: null })).find((i) => i.id === it.id);
        if (got.due_at.startsWith(ymd(d2))) break;
        await settle(1000);
      }
      if (!got.due_at.startsWith(ymd(d2))) throw err || new Error('日历上拖到下一天没生效：' + got.due_at);
    }
    await invoke('delete_item', { id: it.id });
    return got.due_at;
  });
  await step('键盘：↓ 选中，T 推到明天，空格完成', async () => {
    const a = await invoke('add_item', { raw: '今天 23:58 KB-ONE 键盘测试一', onDate: null });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(900);
    document.activeElement && document.activeElement.blur();
    const key = (k) => document.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
    for (let i = 0; i < 30 && state.sel !== a.id; i++) key('ArrowDown');
    if (state.sel !== a.id) throw new Error('↓ 选不到这一条');
    if (!document.querySelector(`#list .item.sel[data-id="${a.id}"]`)) throw new Error('选中的没有标出来');
    key('t');
    await settle(900);
    let got = (await invoke('list_items', { view: 'all', category: null, query: null })).find((i) => i.id === a.id);
    const tm = new Date(Date.now() + 86400e3);
    if (!got.due_at.startsWith(ymd(tm))) throw new Error('T 没推到明天：' + got.due_at);
    document.querySelector('#side .nav[data-view="upcoming"]').click();
    await settle(900);
    state.sel = a.id;
    key(' ');
    await settle(1500);
    got = (await invoke('list_items', { view: 'done', category: null, query: null })).find((i) => i.id === a.id);
    if (!got) throw new Error('空格没完成');
    await invoke('delete_item', { id: a.id });
    return 'ok';
  });
  await step('周计划拖动排顺序、子任务进度环', async () => {
    const wk = await invoke('plan_week', { week: null });
    const sec0 = wk.sections[0];
    const ids = await invoke('plan_add', { week: wk.week, section: sec0, texts: ['排序甲', '排序乙'], after: null });
    await invoke('plan_move', { id: ids[1], section: sec0, before: ids[0] });
    const w2 = await invoke('plan_week', { week: null });
    const order = w2.lines.filter((l) => ids.includes(l.id)).map((l) => l.text).join('');
    if (order !== '排序乙排序甲') throw new Error('顺序不对：' + order);
    for (const id of ids) await invoke('plan_delete', { id });
    const it = await invoke('add_item', { raw: '整理 RG-ONE 资料', onDate: null });
    await invoke('sub_add', { itemId: it.id, texts: ['一', '二'], after: null });
    document.querySelector('#side .nav[data-view="upcoming"]').click();
    await settle(900);
    await until(() => document.querySelector(`#list .item[data-id="${it.id}"] svg.ring`));
    if (!document.querySelector(`#list .item[data-id="${it.id}"] svg.ring`)) throw new Error('没显示进度环');
    await invoke('delete_item', { id: it.id });
    return order;
  });
  await step('桌面小窗：打开、记一条（有时间 / 没写时间都马上显示）、直接改标题和时间、打勾、取消、换颜色、收成竖边、关掉', async () => {
    const { listen, emit } = window.__TAURI__.event;
    await invoke('widget_set', { on: true, top: true });
    await settle(600);
    if (!(await invoke('window_visible', { label: 'widget' }))) throw new Error('小窗没显示出来');
    if (!(await invoke('get_settings')).widget_top) throw new Error('钉在最前面没存上');
    let un;
    const res = await new Promise((resolve, reject) => {
      listen('widget-selftest-result', (e) => resolve(e.payload)).then((f) => { un = f; });
      setTimeout(() => reject(new Error('小窗 20 秒内没回话')), 20000);
      setTimeout(() => emit('widget-selftest', { raw: '今天 23:57 WG-DESK 小窗记的', find: 'WG-DESK', raw2: 'WG-NOTIME 小窗没写时间', find2: 'WG-NOTIME' }), 300);
    }).finally(() => un && un());
    if (!res.ok) throw new Error(res.log.join(' | '));
    const done = (await items('done')).find((i) => i.id === res.id);
    if (!done) throw new Error('小窗里打勾了，但没有记成完成');
    const it2 = (await items('upcoming')).find((i) => i.id === res.id2);
    if (!it2) throw new Error('小窗里改了时间的不在「未来」里');
    if (!it2.title.endsWith('改过了')) throw new Error('小窗里改的标题没存上：' + it2.title);
    const tm = new Date(); tm.setDate(tm.getDate() + 1);
    if (!it2.due_at || !it2.due_at.startsWith(ymd(tm) + ' 09:00')) throw new Error('小窗里改的时间不对：' + it2.due_at);
    const sz0 = await invoke('window_size', { label: 'widget' });
    await invoke('widget_fold', { fold: true });
    let sz1;
    for (let i = 0; i < 15; i++) {
      await settle(200);
      sz1 = await invoke('window_size', { label: 'widget' });
      if (sz1 && sz1[0] <= 40) break;
    }
    if (!(await invoke('get_settings')).widget_folded) throw new Error('收起状态没存上');
    if (!sz1 || sz1[0] > 40) throw new Error('没收成竖边：' + JSON.stringify(sz1));
    await invoke('widget_fold', { fold: false });
    let sz2;
    for (let i = 0; i < 15; i++) {
      await settle(200);
      sz2 = await invoke('window_size', { label: 'widget' });
      if (sz2 && sz2[0] >= 200) break;
    }
    if (!sz2 || Math.abs(sz2[0] - sz0[0]) > 2 || Math.abs(sz2[1] - sz0[1]) > 2) throw new Error(`展开后大小不对：${JSON.stringify(sz0)} → ${JSON.stringify(sz2)}`);
    await invoke('widget_set', { on: false, top: false });
    await settle(400);
    if (await invoke('window_visible', { label: 'widget' })) throw new Error('收起以后还显示着');
    await invoke('delete_item', { id: res.id });
    await invoke('delete_item', { id: res.id2 });
    return res.log.join(' · ') + ` · 竖边 ${sz1.map(Math.round).join('×')}`;
  });
  await step('下班收尾：列出没做完的，明天 / 本周 / 不做了 / 收起', async () => {
    const { listen, emit } = window.__TAURI__.event;
    const a = await invoke('add_item', { raw: '今天 23:56 WU-AAA 收尾推明天', onDate: null });
    const b = await invoke('add_item', { raw: '今天 23:56 WU-BBB 收尾不做了', onDate: null });
    const c = await invoke('add_item', { raw: '今天 23:56 WU-CCC 收尾推本周', onDate: null });
    await invoke('wrapup_open');
    const w = await invoke('wrapup_alert');
    if (!w || ![a, b, c].every((x) => w.items.some((i) => i.id === x.id))) throw new Error('收尾里没列全：' + JSON.stringify(w && w.items.map((i) => i.title)));
    let shown = false;
    for (let i = 0; i < 15 && !shown; i++) { await settle(200); shown = await invoke('window_visible', { label: 'reminder' }); }
    let un;
    const res = await new Promise((resolve, reject) => {
      listen('reminder-selftest-result', (e) => resolve(e.payload)).then((f) => { un = f; });
      setTimeout(() => reject(new Error('提醒窗口 8 秒内没回话')), 8000);
      setTimeout(() => emit('reminder-selftest', { steps: [['WU-AAA', 'tomorrow'], ['WU-CCC', 'week'], ['WU-BBB', 'drop']], close: true }), 300);
    }).finally(() => un && un());
    if (!res.ok) throw new Error(res.log.join(' | '));
    if (!shown) throw new Error('提醒窗口没弹出来（窗口里：' + res.log.join(' | ') + '）');
    const all = await items('all');
    const get = (x) => all.find((i) => i.id === x.id);
    const tm = ymd(new Date(Date.now() + 86400e3));
    if (!get(a) || !get(a).due_at.startsWith(tm)) throw new Error('「明天」没改到明天：' + (get(a) && get(a).due_at));
    if (!get(c) || !get(c).due_at.startsWith(w.week_date)) throw new Error(`「${w.week_label}」没改过去：` + (get(c) && get(c).due_at));
    if (get(b)) throw new Error('「不做了」没删掉');
    if (await invoke('wrapup_alert')) throw new Error('收起以后还在');
    for (const x of [a, c]) await invoke('delete_item', { id: x.id });
    return res.log.join(' · ');
  });
  await step('外观：深色、主题色、字号，点了就生效', async () => {
    document.querySelector('#side .nav[data-view="settings"]').click();
    await settle(700);
    const css = (k) => getComputedStyle(document.documentElement).getPropertyValue(k).trim().toLowerCase();
    const click = async (look, v) => {
      const b = document.querySelector(`[data-look="${look}"][data-v="${v}"]`);
      if (!b) throw new Error('设置页里没有外观按钮 ' + look + '=' + v);
      b.click();
      await settle(600);
    };
    const w0 = window.innerWidth;
    await click('theme', 'dark');
    if (css('--bg') !== '#17181a') throw new Error('选了深色，背景还是 ' + css('--bg'));
    await click('accent', 'green');
    if (css('--accent') !== '#3fbf6f') throw new Error('深色下选绿色，主色是 ' + css('--accent'));
    await click('theme', 'light');
    if (css('--bg') !== '#fbfbfa' || css('--accent') !== '#16a34a') throw new Error('浅色下：' + css('--bg') + ' ' + css('--accent'));
    await click('font_size', 'l');
    const s = await invoke('get_settings');
    if (s.theme !== 'light' || s.accent !== 'green' || s.font_size !== 'l') throw new Error('没存上：' + [s.theme, s.accent, s.font_size]);
    let w1 = window.innerWidth;
    for (let i = 0; i < 10 && w1 >= w0; i++) { await settle(200); w1 = window.innerWidth; }
    const zoomed = w1 < w0 ? `页面放大了（${w0}→${w1}）` : '页面宽度没变';
    await click('font_size', 'm');
    await click('accent', 'blue');
    await click('theme', 'system');
    if (document.documentElement.dataset.theme || css('--accent') === '#16a34a') throw new Error('改回默认没生效');
    if (w1 >= w0) throw new Error('选了大字号，' + zoomed);
    return zoomed;
  });
  await step('快捷键：按键录入、三个快捷键、重复的不让存', async () => {
    const inp = document.getElementById('s-hotkey-main');
    if (!inp) throw new Error('设置页里没有「打开主窗口」的快捷键');
    inp.focus();
    inp.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', code: 'KeyK', ctrlKey: !IS_MAC, metaKey: IS_MAC, altKey: true, bubbles: true }));
    if (inp.dataset.raw !== 'CommandOrControl+Alt+K') throw new Error('录到的是 ' + inp.dataset.raw);
    const label = inp.value;
    const base = await invoke('get_settings');
    await invoke('save_settings', { s: { ...base, hotkey_main: 'CommandOrControl+Alt+K', hotkey_widget: 'CommandOrControl+Alt+J' } });
    const got = await invoke('get_settings');
    if (got.hotkey_main !== 'CommandOrControl+Alt+K' || got.hotkey_widget !== 'CommandOrControl+Alt+J') throw new Error('没存上');
    let dup = '';
    try { await invoke('save_settings', { s: { ...got, hotkey_widget: 'CommandOrControl+Alt+K' } }); } catch (e) { dup = String(e); }
    if (!dup.includes('重复')) throw new Error('重复的快捷键也存进去了：' + dup);
    if ((await invoke('get_settings')).hotkey_widget !== 'CommandOrControl+Alt+J') throw new Error('存失败了却改了设置');
    await invoke('save_settings', { s: { ...got, hotkey_main: '', hotkey_widget: '' } });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(500);
    return '显示成 ' + label;
  });
  // ---------- 0.16：未来 7 天、右键菜单、农历节假日、设置分页、历史周计划 ----------
  const waitFor = async (fn, ms = 4000) => { for (let t = 0; t < ms / 100; t++) { const v = fn(); if (v) return v; await settle(100); } return fn(); };
  await step('未来7天：一天一组，空的日子也列出来', async () => {
    const it = await invoke('add_item', { raw: '3天后上午10点 N7-TEST 跟进', onDate: null });
    const far = await invoke('add_item', { raw: '30天后上午10点 N7-FAR 跟进', onDate: null });
    document.querySelector('#side .nav[data-view="next7"]').click();
    const ok = await waitFor(() => document.querySelectorAll('#list .day7').length === 7 && document.querySelector(`#list .item[data-id="${it.id}"]`));
    const n = document.querySelectorAll('#list .day7').length;
    const txt = document.getElementById('list').textContent;
    await invoke('delete_item', { id: it.id });
    await invoke('delete_item', { id: far.id });
    if (n !== 7) throw new Error('应该有 7 天，实际 ' + n);
    if (!ok) throw new Error('3 天后的那条不在未来7天里');
    if (txt.includes('N7-FAR')) throw new Error('30 天后的也显示出来了');
    const c = await invoke('counts');
    return 'next7=' + c.next7;
  });
  await step('右键菜单：改时间、设分类、删除', async () => {
    // CI 上过了早上 9 点，简报等提醒窗口会弹出来抢焦点、列表会滚动，菜单就被关掉；这一步里先不因失焦、滚动、改大小关菜单
    window.removeEventListener('blur', closeCtx);
    window.removeEventListener('resize', closeCtx);
    document.removeEventListener('scroll', closeCtx, true);
    // CI 机器上真实鼠标停在哪里不确定，菜单弹到鼠标下面时会触发悬停、打开别的子菜单；这一步只认测试自己发的事件
    const noHover = (e) => { if (e.isTrusted) e.stopPropagation(); };
    document.addEventListener('mouseover', noHover, true);
    try {
    const it = await invoke('add_item', { raw: '右键测试 RC-01', onDate: null });
    document.querySelector('#side .nav[data-view="upcoming"]').click();
    const rowOf = () => document.querySelector(`#list .item[data-id="${it.id}"]`);
    await waitFor(rowOf);
    const rc = (el) => { const r = el.getBoundingClientRect(); el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: r.left + 40, clientY: r.top + 10 })); };
    const menuBtn = (label, root = document) => {
      const b = root && [...root.querySelectorAll('.ctx-menu .ctx-it')].find((x) => x.textContent.includes(label));
      if (!b) throw new Error(`菜单里没找到「${label}」，现在的菜单：` + [...document.querySelectorAll('.ctx-menu')].map((m) => m.textContent).join(' / '));
      return b;
    };
    rc(rowOf().querySelector('.title'));
    if (!document.querySelector('.ctx-menu')) throw new Error('右键没有弹出菜单');
    // 改时间 → 明天 9:00
    menuBtn('改时间').click();
    await settle(100);
    const sub = document.querySelector('.ctx-menu.ctx-sub');
    if (!sub) throw new Error('改时间没有子菜单');
    menuBtn('明天 9:00', sub).click();
    let got;
    for (let t = 0; t < 20; t++) { got = (await items('all')).find((i) => i.id === it.id); if (got.due_at) break; await settle(150); }
    if (!got.due_at || !got.due_at.endsWith('09:00:00')) throw new Error('改时间没生效：' + got.due_at);
    // 设分类
    document.querySelector('#side .nav[data-view="all"]').click();
    await waitFor(rowOf);
    rc(rowOf().querySelector('.title'));
    menuBtn('设分类').click();
    await settle(100);
    const cat = (await invoke('get_settings')).categories[1];
    menuBtn(cat, document.querySelector('.ctx-menu.ctx-sub')).click();
    for (let t = 0; t < 20; t++) { got = (await items('all')).find((i) => i.id === it.id); if (got.category === cat) break; await settle(150); }
    if (got.category !== cat) throw new Error('设分类没生效：' + got.category);
    // 删除要点两下
    await waitFor(rowOf);
    await settle(300);
    rc(rowOf().querySelector('.title'));
    const del = menuBtn('删除');
    del.click();
    if (!document.querySelector('.ctx-menu')) throw new Error('点一下删除菜单就关了，没让确认');
    del.click();
    await settle(500);
    if ((await items('all')).some((i) => i.id === it.id)) throw new Error('删除没生效');
    // 空白处右键不弹浏览器菜单
    const ev = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 5, clientY: 5 });
    document.getElementById('head').dispatchEvent(ev);
    if (!ev.defaultPrevented) throw new Error('空白处还会弹出浏览器菜单');
    return got.due_at + ' · ' + cat;
    } finally {
      window.addEventListener('blur', closeCtx);
      window.addEventListener('resize', closeCtx);
      document.addEventListener('scroll', closeCtx, true);
      document.removeEventListener('mouseover', noHover, true);
    }
  });
  await step('日历：农历、节气、节假日（休 / 班）', async () => {
    document.querySelector('#side .nav[data-view="calendar"]').click();
    await waitFor(() => document.querySelector('.cal-day .lu'));
    state.calMonth = new Date(2027, 1, 1);
    state.calSel = '2027-02-06';
    renderHead();
    await renderCalendar();
    const cell = (d) => document.querySelector(`.cal-day[data-date="${d}"]`);
    const lu = (d) => cell(d).querySelector('.lu').textContent;
    const hol = (d) => (cell(d).querySelector('.hol') || {}).textContent || '';
    const res = [lu('2027-02-05'), lu('2027-02-06'), lu('2027-02-04'), lu('2027-02-20'), hol('2027-02-05'), hol('2027-02-13'), hol('2027-02-14'), hol('2027-02-15')];
    const want = ['除夕', '春节', '立春', '元宵节', '休', '休', '班', ''];
    if (res.join() !== want.join()) throw new Error(`应该是 ${want}，实际 ${res}`);
    if (!document.getElementById('list').textContent.includes('农历正月初一')) throw new Error('下面没写农历');
    state.calMonth = null; state.calSel = null;
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    return res.join(' ');
  });
  await step('日历：自己加事件（跨几天、选颜色）、在日历上点结束那天、改、删', async () => {
    document.querySelector('#side .nav[data-view="calendar"]').click();
    await waitFor(() => document.querySelector('.cal-day .lu'));
    state.calMonth = new Date(2027, 2, 1);
    state.calSel = '2027-03-08';
    renderHead();
    await renderCalendar();
    document.querySelector('#head [data-act="ev-new"]').click();
    const t = await waitFor(() => document.getElementById('ev-title'));
    if (document.activeElement !== t) throw new Error('打开表单后输入框没拿到焦点');
    t.value = 'EV-TRIP 去旅游';
    t.dispatchEvent(new Event('input', { bubbles: true }));
    // 表单开着时点日历上的一天 = 选结束日期
    document.querySelector('.cal-day[data-date="2027-03-10"]').click();
    await settle(100);
    if (document.getElementById('ev-end').value !== '2027-03-10') throw new Error('点日历没改结束日期：' + document.getElementById('ev-end').value);
    if (!document.querySelector('.cal-day[data-date="2027-03-09"] .ev.draft')) throw new Error('没有预览条');
    if (document.getElementById('ev-title') !== t || t.value !== 'EV-TRIP 去旅游') throw new Error('预览时输入框被重画了');
    document.querySelector('.ev-sw[data-c="#34C759"]').click();
    await settle(50);
    document.querySelector('[data-act="ev-save"]').click();
    await waitFor(() => !state.evForm && document.querySelector('.cal-day[data-date="2027-03-08"] .ev[data-eid]'));
    const evs = await invoke('event_list', { start: '2027-03-01', end: '2027-03-31' });
    const ev = evs.find((e) => e.title === 'EV-TRIP 去旅游');
    if (!ev || ev.start !== '2027-03-08' || ev.end !== '2027-03-10' || ev.color !== '#34C759') throw new Error('存的不对：' + JSON.stringify(evs));
    const bar = (d) => document.querySelector(`.cal-day[data-date="${d}"] .ev[data-eid="${ev.id}"]`);
    if (!bar('2027-03-09') || !bar('2027-03-10') || bar('2027-03-11') || bar('2027-03-07')) throw new Error('条没连上那三天');
    if (!bar('2027-03-08').textContent.includes('EV-TRIP') || bar('2027-03-09').textContent.includes('EV-TRIP')) throw new Error('名字应该只写在第一天');
    if (getComputedStyle(bar('2027-03-08')).backgroundColor !== 'rgb(52, 199, 89)') throw new Error('颜色不对：' + getComputedStyle(bar('2027-03-08')).backgroundColor);
    // 跨周的：周一那格再写一次名字；每年都有的，第二年也出来
    const id2 = await invoke('event_save', { id: null, title: 'EV-WEEK', start: '2027-03-13', end: '2027-03-16', color: '#FFCC00', yearly: true });
    await renderCalendar();
    const b2 = (d) => document.querySelector(`.cal-day[data-date="${d}"] .ev[data-eid="${id2}"]`);
    if (!b2('2027-03-15') || !b2('2027-03-15').textContent.includes('EV-WEEK') || b2('2027-03-14').textContent.includes('EV-WEEK')) throw new Error('跨周的条不对');
    if (!(await invoke('event_list', { start: '2028-03-01', end: '2028-03-31' })).some((e) => e.id === id2 && e.start === '2028-03-13')) throw new Error('每年的第二年没出来');
    // 点条修改，再删掉
    bar('2027-03-09').click();
    await waitFor(() => state.evForm && state.evForm.id === ev.id && document.querySelector('[data-act="ev-del"]'));
    document.querySelector('[data-act="ev-del"]').click();
    await waitFor(() => !state.evForm && !document.querySelector(`.ev[data-eid="${ev.id}"]`));
    await invoke('event_delete', { id: id2 });
    if ((await invoke('event_list', { start: '2027-03-01', end: '2027-03-31' })).length) throw new Error('没删干净');
    state.calMonth = null; state.calSel = null;
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    return ev.color;
  });
  await step('设置分页：一次只显示一页', async () => {
    document.querySelector('#side .nav[data-view="settings"]').click();
    await waitFor(() => document.querySelector('.set-tabs'));
    const visible = () => [...document.querySelectorAll('.settings section')].filter((x) => !x.hidden).length;
    const all = document.querySelectorAll('.settings section').length;
    const first = visible();
    document.querySelector('[data-set-tab="plan"]').click();
    await settle(100);
    const mon = document.getElementById('s-plan-mon');
    if (!mon || !mon.offsetParent) throw new Error('点了「周计划」看不到周一提醒开关');
    if (document.getElementById('s-key').offsetParent) throw new Error('「周计划」页里还显示着 AI 设置');
    document.querySelector('[data-set-tab="ai"]').click();
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    if (first >= all) throw new Error('所有设置还是排在一页');
    return `${all} 块分成 ${document.querySelectorAll('.set-tabs button').length || 7} 页`;
  });
  await step('周计划历史：列出以前每一周，点一下跳过去', async () => {
    const old = ymd(new Date(Date.now() - 21 * 86400e3));
    const oldIds = await invoke('plan_add', { week: old, section: (await invoke('get_settings')).plan_sections[0], texts: ['三周前 HX-OLD'], after: null });
    document.querySelector('#side .nav[data-view="plan"]').click();
    await waitFor(() => document.querySelector('[data-act="plan-hist"]'));
    document.querySelector('[data-act="plan-hist"]').click();
    const rows = await waitFor(() => document.querySelectorAll('.ph-row').length >= 2 && document.querySelectorAll('.ph-row'));
    if (!rows) throw new Error('历史里周数不够：' + document.querySelectorAll('.ph-row').length);
    const target = [...document.querySelectorAll('.ph-row')].find((r) => r.textContent.includes('HX-OLD'));
    if (!target) throw new Error('历史里没有三周前那一周');
    target.click();
    await waitFor(() => state.planData && state.planData.week === target.dataset.week && document.getElementById('list').textContent.includes('HX-OLD'));
    if (!document.getElementById('list').textContent.includes('HX-OLD')) throw new Error('没跳到那一周');
    await invoke('plan_delete', { id: oldIds[0] });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    return rows.length + ' 周';
  });
  await step('AI 洞察：标优先级、右键改优先级', async () => {
    const it = await invoke('add_item', { raw: '今天 23:30 前给 PX-QA 报价', onDate: null });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(900);
    const rowOf = () => document.querySelector(`#list .item[data-id="${it.id}"]`);
    if (!rowOf()) throw new Error('今天页没有这一条');
    const b = rowOf().querySelector('.prio');
    if (!b || !b.classList.contains('p-high')) throw new Error('今天截止的报价没有标「高」：' + (b ? b.className : '没有标'));
    const menu = itemMenu((await items('today')).find((i) => i.id === it.id), rowOf());
    const pm = menu.find((e) => e.label && e.label.startsWith('优先级'));
    if (!pm || !pm.sub) throw new Error('右键菜单里没有「优先级」');
    await pm.sub.find((e) => e.label === '优先级低').fn();
    await settle(700);
    const b2 = rowOf() && rowOf().querySelector('.prio');
    if (!b2 || !b2.classList.contains('p-low') || !b2.classList.contains('mine')) throw new Error('改成低以后没变：' + (b2 ? b2.className : '没有标'));
    await invoke('set_prio', { id: it.id, level: '' });
    await settle(500);
    if (!rowOf().querySelector('.prio.p-high')) throw new Error('交给自动判断以后没回到高');
    await invoke('delete_item', { id: it.id });
    return b.title.slice(0, 40);
  });
  await step('AI 洞察：哪天排太满 → 照建议挪', async () => {
    const base = await invoke('get_settings');
    const ids = [];
    try {
      await invoke('save_settings', { s: { ...base, overload_max: 2 } });
      for (const t of ['10:00', '11:00', '15:00', '16:00']) ids.push((await invoke('add_item', { raw: `后天 ${t} 整理 OV${t.slice(0, 2)} 的资料`, onDate: null })).id);
      const day = (await items('next7')).find((i) => i.id === ids[0]).due_at.slice(0, 10);
      document.querySelector('#side .nav[data-view="next7"]').click();
      let card = null;
      for (let i = 0; i < 10 && !card; i++) { await settle(300); card = document.querySelector(`#list .adv.over[data-day="${day}"]`); }
      if (!card) throw new Error('排了 4 件（上限 2 件）没有超载提醒');
      const n = card.querySelectorAll('.ov-row').length;
      if (n < 2) throw new Error('建议挪的件数不对：' + n);
      if (!document.querySelector(`#list .day7.over7[data-date="${day}"]`)) throw new Error('未来7天里那天没标「排得有点满」');
      const onDay = async () => (await items('next7')).filter((i) => i.due_at.slice(0, 10) === day).length;
      const before = await onDay();
      card.querySelector('[data-act="ov-apply"]').click();
      await settle(900);
      const moved = before - (await onDay());
      if (moved !== n) throw new Error(`建议挪 ${n} 件，挪走了 ${moved} 件`);
      if ((await invoke('advise_get')).overloads.some((o) => o.day === day && o.moves.length)) throw new Error('挪完了提醒还在');
      return `${day} 挪走 ${moved} 件`;
    } finally {
      await invoke('save_settings', { s: { ...(await invoke('get_settings')), overload_max: base.overload_max } });
      for (const id of ids) await invoke('delete_item', { id });
    }
  });
  await step('AI 洞察：待安排建议放哪天 → 接受', async () => {
    const it = await invoke('add_item', { raw: '给 KX-PL 发样品单', onDate: null });
    // 前面的步骤可能在待安排里留了很多条：设成高，排在建议的最前面
    await invoke('set_prio', { id: it.id, level: 'high' });
    state.suggMore = true;
    localStorage.setItem('sugg-open', '1');
    document.querySelector('#side .nav[data-view="upcoming"]').click();
    let row = null;
    for (let i = 0; i < 10 && !row; i++) { await settle(300); row = document.querySelector(`#list .sg-row[data-id="${it.id}"]`); }
    if (!row) throw new Error('未来里没有给待安排的这条建议日子');
    const label = row.querySelector('.sg-d').textContent;
    row.querySelector('[data-act="sg-accept"]').click();
    await settle(1000);
    if ((await items('later')).some((i) => i.id === it.id)) throw new Error('接受以后还在待安排里');
    const got = (await items('all')).find((i) => i.id === it.id);
    if (!got || !got.due_at) throw new Error('接受以后没有时间');
    await invoke('delete_item', { id: it.id });
    return `${label} → ${got.due_at}`;
  });
  await step('AI 洞察：回顾页里「这周的发现」', async () => {
    document.querySelector('#side [data-view="review"]').click();
    // 前面的步骤翻到过上个月：翻回本周才有
    await until(() => document.querySelector('#list .review-card'));
    document.querySelector('#list [data-act="rev-kind"][data-kind="week"]').click();
    const facts = (await invoke('week_insight')).facts.length;
    let card = null;
    for (let i = 0; i < 10 && !card; i++) { await settle(300); card = document.querySelector('#list .review-card .wk-part'); }
    if (!card && facts) throw new Error('回顾里没有这周的发现');
    const a = await invoke('advise_get');
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    return facts + ' 条 · 超载 ' + a.overloads.length + ' · 建议 ' + a.sugg.length;
  });
  await step('在分类下记一条 → 归到这个分类，不跳走', async () => {
    const cat = (await invoke('get_settings')).categories[0];
    if (!cat) return '没有分类，跳过';
    document.querySelector(`#side .nav[data-cat="${cat}"]`).click();
    await settle(500);
    const q = document.getElementById('quick');
    if (!q.placeholder.includes(cat)) throw new Error('输入框没提示会记到这个分类：' + q.placeholder);
    q.value = '明天 CT-CAT 分类里记的';
    press(q, 'Enter');
    let el = null;
    for (let i = 0; i < 10 && !el; i++) { await settle(300); el = [...document.querySelectorAll('#list .item')].find((e) => e.textContent.includes('CT-CAT')); }
    const active = document.querySelector('#side .nav.active');
    if (!active || active.dataset.cat !== cat) throw new Error('跳出了分类，当前：' + (active && active.textContent));
    if (!el) throw new Error('分类列表里没有刚记的');
    const id = Number(el.dataset.id);
    const it = (await invoke('list_items', { view: 'all', category: cat, query: null })).find((i) => i.id === id);
    if (!it || it.category !== cat) throw new Error('没归到分类：' + (it && it.category));
    await invoke('delete_item', { id });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    return cat;
  });
  // ---------- 0.21.0：点空白处收起、优先级底色、本月日历格、多选批量操作 ----------
  await step('点空白处 / Esc 收起详情和改时间', async () => {
    const it = await invoke('add_item', { raw: 'BLANK-AB 点空白收起', onDate: null });
    document.querySelector('#side .nav[data-view="all"]').click();
    const row = () => document.querySelector(`#list .item[data-id="${it.id}"]`);
    await until(row);
    if (!row()) throw new Error('待安排里没有这一条：' + JSON.stringify(it) + ' 当前：' + (document.querySelector('#side .nav.active') || {}).textContent);
    row().querySelector('[data-act="d-open"]').click();
    if (!(await until(() => row() && row().querySelector('.detail .note-input')))) throw new Error('详情没展开');
    document.getElementById('head').querySelector('h1').click();
    if (!(await until(() => row() && !row().querySelector('.detail')))) throw new Error('点空白处详情没收起');
    row().querySelector('[data-act="d-open"]').click();
    await until(() => row() && row().querySelector('.detail .note-input'));
    press(document.body, 'Escape');
    if (!(await until(() => row() && !row().querySelector('.detail')))) throw new Error('按 Esc 详情没收起');
    row().querySelector('[data-act="edit"]').click();
    await until(() => row() && row().querySelector('.edit'));
    document.getElementById('scroll').click();
    if (!(await until(() => row() && !row().querySelector('.edit')))) throw new Error('点空白处改时间没收起');
    // 点在详情里面不收起
    row().querySelector('[data-act="d-open"]').click();
    await until(() => row() && row().querySelector('.detail .note-input'));
    row().querySelector('.detail').click();
    await settle(300);
    if (!row().querySelector('.detail')) throw new Error('点在详情里面也收起了');
    press(document.body, 'Escape');
    await until(() => row() && !row().querySelector('.detail'));
    await invoke('delete_item', { id: it.id });
    return 'ok';
  });
  await step('优先级整行底色，设置里能换颜色', async () => {
    const it = await invoke('add_item', { raw: '今天 23:40 前给 PR-TINT 报价', onDate: null });
    await invoke('set_prio', { id: it.id, level: 'high' });
    document.querySelector('#side .nav[data-view="today"]').click();
    const row = () => document.querySelector(`#list .item[data-id="${it.id}"]`);
    if (!(await until(() => row() && row().classList.contains('pr-high')))) throw new Error('高优先级这一行没有底色：' + (row() ? row().className : '没找到'));
    const bg = getComputedStyle(row()).backgroundColor;
    const panel = getComputedStyle(document.querySelector('#list .box')).backgroundColor;
    if (bg === panel || bg === 'rgba(0, 0, 0, 0)') throw new Error('底色没变：' + bg);
    const old = (await invoke('get_settings')).prio_colors.high;
    await invoke('set_look', { prioColors: { high: '#3b82f6' } });
    state.settings = await invoke('get_settings');
    applyLook(state.settings);
    await settle(200);
    const bg2 = getComputedStyle(row()).backgroundColor;
    if (bg2 === bg) throw new Error('换了颜色底色没变');
    await invoke('set_look', { prioColors: { high: '' } });
    state.settings = await invoke('get_settings');
    applyLook(state.settings);
    await renderList();
    if (row().classList.contains('pr-high')) throw new Error('选了「无」还有底色');
    await invoke('set_look', { prioColors: { high: old }, catColor: [state.settings.categories[0], '#ec4899'] });
    state.settings = await invoke('get_settings');
    applyLook(state.settings);
    if (catColor(0) !== '#ec4899') throw new Error('分类颜色没换上：' + catColor(0));
    await invoke('set_look', { catColor: [state.settings.categories[0], ''] });
    state.settings = await invoke('get_settings');
    await invoke('delete_item', { id: it.id });
    return bg + ' → ' + bg2;
  });
  await step('左栏连续记录：平时一行，点一下展开这个月的日历格', async () => {
    localStorage.removeItem('streak-open');
    await renderSide();
    if (document.querySelector('#side .month-heat')) throw new Error('没收成一行');
    document.querySelector('#side .streak-card').click();
    if (!(await until(() => document.querySelector('#side .month-heat')))) throw new Error('点了没展开');
    const cells = document.querySelectorAll('#side .month-heat .mc[data-d]').length;
    const today = document.querySelector('#side .month-heat .mc.today');
    if (!today || Number(today.textContent) !== new Date().getDate()) throw new Error('本月日历格里没有今天');
    if (cells !== new Date().getDate()) throw new Error(`格子数不对：${cells}`);
    document.querySelector('#side .streak-card').click();
    if (!(await until(() => !document.querySelector('#side .month-heat')))) throw new Error('再点没收起');
    return cells + ' 天';
  });
  await step('多选：批量完成、删除和撤销、清空已完成和撤销', async () => {
    const ids = [];
    for (const t of ['MS-AA 多选', 'MS-BB 多选', 'MS-CC 多选']) ids.push((await invoke('add_item', { raw: t, onDate: null })).id);
    document.querySelector('#side .nav[data-view="all"]').click();
    const row = (id) => document.querySelector(`#list .item[data-id="${id}"]`);
    await until(() => ids.every(row));
    // 刚记的三条会触发几次重画，等画完再点
    await settle(600);
    await until(() => ids.every(row));
    const ctrl = (el, extra = {}) => el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, ctrlKey: !extra.shift, shiftKey: !!extra.shift }));
    ctrl(row(ids[0]).querySelector('.body'));
    ctrl(row(ids[2]).querySelector('.body'), { shift: true });
    if (!(await until(() => document.querySelector('.bulk')))) throw new Error('多选条没出来');
    // Shift 连选：从第一条到第三条之间（按列表上的顺序）都要选上
    const order = [...document.querySelectorAll('#list .item[data-id]')].map((e) => Number(e.dataset.id));
    const [a, z] = [order.indexOf(ids[0]), order.indexOf(ids[2])].sort((x, y) => x - y);
    const want = order.slice(a, z + 1);
    const got = [...document.querySelectorAll('#list .item.multi')].map((e) => Number(e.dataset.id));
    if (want.length < 2 || want.some((x) => !got.includes(x))) throw new Error(`Shift 连选没选上一段：选了 ${got} · 应该 ${want} · 列表 ${order.slice(0, 12)} · 本条 ${ids}`);
    // 重新只选前两条，一起完成
    clearMulti();
    ctrl(row(ids[0]).querySelector('.body'));
    ctrl(row(ids[1]).querySelector('.body'));
    if (document.querySelectorAll('#list .item.multi').length !== 2) throw new Error('Ctrl 点选不对');
    document.querySelector('.bulk [data-bulk="done"]').click();
    let done = [];
    for (let i = 0; i < 20; i++) { done = (await items('done')).map((x) => x.id); if (done.includes(ids[0]) && done.includes(ids[1])) break; await settle(150); }
    if (!done.includes(ids[0]) || !done.includes(ids[1]) || done.includes(ids[2])) throw new Error('批量完成不对');
    if (document.querySelector('.bulk')) throw new Error('做完以后多选条没收起');
    // 已完成：选择 → 选两条 → 删除要点两下 → 撤销
    document.querySelector('#side .nav[data-view="done"]').click();
    await until(() => row(ids[0]) && document.querySelector('#head [data-bulk="mode"]'));
    document.querySelector('#head [data-bulk="mode"]').click();
    await until(() => document.querySelector('.bulk'));
    row(ids[0]).querySelector('.check').click();
    row(ids[1]).querySelector('.body').click();
    if ((await items('done')).filter((x) => ids.includes(x.id)).length !== 2) throw new Error('选择模式下点勾不该恢复');
    const del = () => document.querySelector('.bulk [data-bulk="del"]');
    del().click();
    if (!del().classList.contains('armed')) throw new Error('删除没让确认');
    del().click();
    for (let i = 0; i < 20 && (await items('done')).some((x) => x.id === ids[0]); i++) await settle(150);
    if ((await items('done')).some((x) => ids.slice(0, 2).includes(x.id))) throw new Error('批量删除没生效');
    const undo = await until(() => document.querySelector('#toast:not(.hidden) .toast-btn'));
    if (!undo) throw new Error('删除后没有撤销');
    undo.click();
    for (let i = 0; i < 20 && !(await items('done')).some((x) => x.id === ids[0]); i++) await settle(150);
    if ((await items('done')).filter((x) => ids.includes(x.id)).length !== 2) throw new Error('撤销删除没恢复');
    // 一键清空已完成 → 撤销
    const before = (await items('done')).length;
    await until(() => document.querySelector('#head [data-bulk="clear"]'));
    document.querySelector('#head [data-bulk="clear"]').click();
    await until(() => document.querySelector('#head [data-bulk="clear"].danger-soft'));
    document.querySelector('#head [data-bulk="clear"]').click();
    for (let i = 0; i < 20 && (await items('done')).length; i++) await settle(150);
    if ((await items('done')).length) throw new Error('清空已完成没清干净');
    const undo2 = await until(() => document.querySelector('#toast:not(.hidden) .toast-btn'));
    undo2.click();
    for (let i = 0; i < 20 && (await items('done')).length < before; i++) await settle(150);
    if ((await items('done')).length !== before) throw new Error('撤销清空没全部恢复');
    await invoke('delete_items', { ids });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    return `清空 ${before} 条后恢复`;
  });
  // ---------- 0.22.0：按日期筛选、分类自动同步进周计划 ----------
  await step('按日期筛选：只看明天 / 点分组标题只看这一天 / 筛着某天记的排到这天', async () => {
    const a = await invoke('add_item', { raw: '明天 9 点 DF-AAA 筛选', onDate: null, category: null });
    const b = await invoke('add_item', { raw: '后天 9 点 DF-BBB 筛选', onDate: null, category: null });
    const has = (code) => [...document.querySelectorAll('#list .item')].some((e) => e.textContent.includes(code));
    document.querySelector('#side .nav[data-view="upcoming"]').click();
    await until(() => document.querySelector('#list .dayf [data-f="tomorrow"]') && has('DF-BBB'));
    document.querySelector('#list .dayf [data-f="tomorrow"]').click();
    if (!(await until(() => has('DF-AAA') && !has('DF-BBB')))) throw new Error('筛「明天」后还显示别的日子');
    if (!document.querySelector('#list .dayf [data-f="tomorrow"].on')) throw new Error('「明天」没标成选中');
    document.querySelector('#list .dayf [data-f=""]').click();
    if (!(await until(() => has('DF-AAA') && has('DF-BBB')))) throw new Error('点「全部」没恢复');
    // 点分组标题：只看这一组
    const head = [...document.querySelectorAll('#list .sec.pick')].find((h) => h.nextElementSibling && h.nextElementSibling.textContent.includes('DF-BBB'));
    if (!head) throw new Error('分组标题不能点');
    head.click();
    if (!(await until(() => has('DF-BBB') && !has('DF-AAA')))) throw new Error('点分组标题没只显示这一天');
    // 筛着「明天」时记一条没写日子的 → 排到明天
    document.querySelector('#list .dayf [data-f="tomorrow"]').click();
    await until(() => !has('DF-BBB'));
    const q = document.getElementById('quick');
    if (!q.placeholder.includes('明天')) throw new Error('输入框没提示记到明天：' + q.placeholder);
    q.value = 'DF-CCC 没写日子';
    press(q, 'Enter');
    let c = null;
    for (let i = 0; i < 20 && !c; i++) { await settle(200); c = (await items('all')).find((x) => x.title.includes('DF-CCC')); }
    const t = new Date(); const tm = new Date(t.getFullYear(), t.getMonth(), t.getDate() + 1);
    const key = `${tm.getFullYear()}-${String(tm.getMonth() + 1).padStart(2, '0')}-${String(tm.getDate()).padStart(2, '0')}`;
    if (!c || !c.due_at || c.due_at.slice(0, 10) !== key) throw new Error('筛着明天记的没排到明天：' + (c && c.due_at));
    // 换到别的页面，筛选恢复成全部
    document.querySelector('#side .nav[data-view="all"]').click();
    await until(() => document.querySelector('#list .dayf [data-f=""].on'));
    await invoke('delete_items', { ids: [a.id, b.id, c.id] });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    return key;
  });
  await step('「待发货」分类的待办自动同步进周计划，两边打勾一起变', async () => {
    const s0 = await invoke('get_settings');
    if (!s0.plan_sections.includes('待发货')) return '没有「待发货」栏，跳过';
    const added = !s0.categories.includes('待发货');
    if (added) await invoke('add_category', { name: '待发货' });
    const it = await invoke('add_item', { raw: '今天 SY-SHIP 发货', onDate: null, category: '待发货' });
    await invoke('counts');
    const line = () => invoke('plan_week', { week: null }).then((w) => w.lines.find((l) => l.item_id === it.id));
    const l = await line();
    if (!l || l.section !== '待发货' || l.auto !== 1) throw new Error('没同步进「待发货」栏：' + JSON.stringify(l));
    document.querySelector('#side .nav[data-view="plan"]').click();
    if (!(await until(() => [...document.querySelectorAll('.pl')].some((e) => e.textContent.includes('SY-SHIP') && e.querySelector('.from.sync'))))) throw new Error('周计划里没显示「来自待办」');
    await invoke('plan_toggle', { id: l.id, done: true });
    if (!(await items('done')).some((x) => x.id === it.id)) throw new Error('周计划打勾，待办没完成');
    await invoke('plan_toggle', { id: l.id, done: false });
    if (!(await items('all')).some((x) => x.id === it.id)) throw new Error('周计划取消打勾，待办没恢复');
    await invoke('complete_item', { id: it.id });
    if (!(await line()).done) throw new Error('待办完成，周计划没划掉');
    await invoke('plan_delete', { id: l.id });
    if (!(await items('done')).some((x) => x.id === it.id)) throw new Error('从周计划拿掉时把待办也删了');
    await invoke('delete_items', { ids: [it.id] });
    if (added) await invoke('delete_category', { name: '待发货' });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    return '已同步';
  });
  await step('0.23 识别：标题去掉时间和「提醒我」，认出优先级', async () => {
    const it = await invoke('add_item', { raw: '下周三中午提醒我跟进 ST-FU-01 的许可激活，比较重要', onDate: null });
    if (/提醒|中午|周三|重要/.test(it.title) || !it.title.includes('ST-FU-01')) throw new Error('标题没去干净：' + it.title);
    if (!it.due_at || !it.due_at.endsWith('12:00:00')) throw new Error('时间不对：' + it.due_at);
    const got = (await items('all')).find((x) => x.id === it.id);
    if (got.prio !== 'high') throw new Error('没认出优先级高：' + got.prio);
    await invoke('delete_items', { ids: [it.id] });
    return it.title;
  });
  await step('0.26 已跟进：选「等客户」「明天」→ 离开今天，标着小标记；记录写进时间线；左栏没有等回复', async () => {
    if (document.querySelector('#side .nav[data-view="waiting"], #side .nav[data-view="inbox"], #side .nav[data-view="later"]')) throw new Error('左栏还有等回复 / 收件箱 / 待安排');
    const it = await invoke('add_item', { raw: '今天 ST-WAIT 等付款', onDate: null });
    document.querySelector('#side .nav[data-view="today"]').click();
    const rowOf = () => document.querySelector(`#list .item[data-id="${it.id}"]`);
    if (!(await until(rowOf))) throw new Error('今天里没有');
    if (rowOf().querySelector('.acts [data-act="fu-wait"]')) throw new Error('还有等回复按钮');
    rowOf().querySelector('.acts [data-act="fu-follow"]').click();
    const panel = await until(() => rowOf() && rowOf().querySelector('.follow'));
    if (!panel) throw new Error('没打开已跟进面板');
    const marks = [...panel.querySelectorAll('.fu-who')].map((b) => b.textContent);
    if (marks.join(',') !== '不用等,等客户,等内部') throw new Error('标记选项不对：' + marks);
    [...panel.querySelectorAll('.fu-who')].find((b) => b.textContent === '等客户').click();
    panel.querySelector('.fu-input').value = '已发 PI';
    panel.querySelector('.fu-go').click();
    await until(() => !rowOf(), 4000);
    if (rowOf()) throw new Error('还占着今天');
    const w = (await items('upcoming')).find((x) => x.id === it.id);
    if (!w || w.wait_on !== '客户') throw new Error('未来里没有，或者没标等客户：' + JSON.stringify(w));
    document.querySelector('#side .nav[data-view="upcoming"]').click();
    if (!(await until(() => rowOf() && rowOf().querySelector('.wait-chip')))) throw new Error('未来里没显示「等客户」小标记');
    if (rowOf().querySelector('.wait-chip').textContent.trim() !== '等客户') throw new Error('小标记不对：' + rowOf().querySelector('.wait-chip').textContent);
    // 详情：时间线里有「已发 PI · 等客户」，再加一条
    rowOf().querySelector('[data-act="d-open"]').click();
    const li = await until(() => document.querySelector('#list .detail .log-input'));
    if (!li) throw new Error('详情里没有跟进记录');
    if (!document.querySelector('#list .detail .logs').textContent.includes('已发 PI · 等客户')) throw new Error('时间线里没有这次：' + document.querySelector('#list .detail .logs').textContent);
    li.value = '客户说明天付款';
    li.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    if (!(await until(() => document.querySelector('#list .detail .logs') && document.querySelector('#list .detail .logs').textContent.includes('客户说明天付款')))) throw new Error('加的记录没显示');
    const d = await invoke('item_detail', { id: it.id });
    if (d.logs.length !== 2) throw new Error('记录条数不对：' + d.logs.length);
    // 再跟进一次、选「不用等」：标记去掉
    const n = new Date(Date.now() + 3 * 86400000);
    await invoke('follow_up', { id: it.id, next: `${ymd(n)} 09:00:00`, text: '', mark: '' });
    if ((await items('upcoming')).find((x) => x.id === it.id).wait_on) throw new Error('选不用等以后还标着');
    await invoke('delete_items', { ids: [it.id] });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    return 'ok';
  });
  // ---------- 0.24.0：今天页指挥中心、AI 收件箱、日报周报 ----------
  await step('0.26 今天页：三个数、点一下只看那一组、按组分好（等客户的到日子了在要跟进里）', async () => {
    const td = ymd(new Date());
    const must = await invoke('add_item', { raw: '今天 23:50 TD-MUST 发货', onDate: null });
    const fu = await invoke('add_item', { raw: '今天 23:50 跟进 TD-FU 报价', onDate: null });
    const w = await invoke('add_item', { raw: '今天 23:50 TD-WAIT 付款', onDate: null });
    await invoke('follow_up', { id: w.id, next: `${td} 00:01:00`, text: '', mark: '内部' });
    document.querySelector('#side .nav[data-view="today"]').click();
    const tiles = await until(() => document.querySelectorAll('#list .t-tiles .t-tile').length === 3 && [...document.querySelectorAll('#list .item')].some((e) => e.textContent.includes('TD-WAIT') && e.querySelector('.wait-chip')));
    if (!tiles) throw new Error('没有三个数，或者等内部的到日子了没回到今天');
    const num = (g) => Number(document.querySelector(`#list .t-tile[data-g="${g}"] .tv`).textContent);
    if (num('must') < 1 || num('follow') < 2) throw new Error(`数不对：必须做 ${num('must')} 要跟进 ${num('follow')}`);
    const secs = [...document.querySelectorAll('#list .sec')].map((e) => e.textContent).join(' ');
    if (!secs.includes('必须做') || !secs.includes('要跟进') || secs.includes('等回复')) throw new Error('分组不对：' + secs);
    const groupOf = (code) => {
      const el = [...document.querySelectorAll('#list .item')].find((e) => e.textContent.includes(code));
      let p = el && el.closest('.box');
      return p && p.previousElementSibling ? p.previousElementSibling.textContent : '';
    };
    if (!groupOf('TD-FU').includes('要跟进')) throw new Error('「跟进 TD-FU」不在要跟进里：' + groupOf('TD-FU'));
    if (!groupOf('TD-WAIT').includes('要跟进')) throw new Error('TD-WAIT 不在要跟进里');
    if (!groupOf('TD-MUST').includes('必须做')) throw new Error('TD-MUST 不在必须做里');
    // 点「要跟进」只看那一组，再点一下显示全部
    document.querySelector('#list .t-tile[data-g="follow"]').click();
    await until(() => document.querySelector('#list .t-tile[data-g="follow"].on'));
    const shown = [...document.querySelectorAll('#list .box .item')].map((e) => e.textContent);
    if (!shown.some((t) => t.includes('TD-FU')) || shown.some((t) => t.includes('TD-MUST'))) throw new Error('只看要跟进不对：' + shown.length);
    document.querySelector('#list .t-tile[data-g="follow"]').click();
    await until(() => !document.querySelector('#list .t-tile.on'));
    // 已完成：做完一件，点「已完成」能看到
    await invoke('complete_item', { id: must.id });
    await settle(300);
    document.querySelector('#list .t-tile[data-g="done"]').click();
    if (!(await until(() => [...document.querySelectorAll('#list .box .item.done')].some((e) => e.textContent.includes('TD-MUST'))))) throw new Error('「已完成」里没有今天做完的');
    document.querySelector('#list .t-tile[data-g="done"]').click();
    await settle(300);
    await invoke('delete_items', { ids: [must.id, fu.id, w.id] });
    await settle(300);
    return `必须做 ${num('must')} · 要跟进 ${num('follow')}`;
  });
  await step('0.24 今天最重要的 3 件事：聚焦下面还有两件，能直接打勾', async () => {
    const a = await invoke('add_item', { raw: '今天 23:30 前给 TOP-A 付尾款', onDate: null });
    const b = await invoke('add_item', { raw: '今天 23:40 前给 TOP-B 发合同', onDate: null });
    const c = await invoke('add_item', { raw: '今天 23:45 前给 TOP-C 报价', onDate: null });
    document.querySelector('#side .nav[data-view="today"]').click();
    let card = null;
    for (let i = 0; i < 25 && !(card && card.querySelector('.top-row')); i++) {
      await settle(400);
      card = document.querySelector('#list .focus');
    }
    if (!card || !card.querySelector('.top-row')) throw new Error('聚焦下面没有第 2、3 件：' + (card && card.textContent));
    const head = card.querySelector('.fc-h b').textContent;
    if (!/最重要的 [23] 件事/.test(head)) throw new Error('标题不对：' + head);
    const r = card.querySelector('.top-row');
    const id = Number(r.dataset.id);
    r.querySelector('[data-act="top-done"]').click();
    await settle(1200);
    if (!(await items('done')).some((x) => x.id === id)) throw new Error('打勾没完成');
    await invoke('delete_items', { ids: [a.id, b.id, c.id] });
    await settle(300);
    return head;
  });
  await step('0.26 拆成多条：输入框里粘一大段，下面直接拆开，改一改、去掉一条，一次保存，能撤销', async () => {
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(500);
    const q = document.getElementById('quick');
    const paste = (text) => {
      const dt = new DataTransfer();
      dt.setData('text/plain', text);
      q.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
    };
    const box = () => document.getElementById('inbox-box');
    const ibRows = () => box().querySelectorAll('.ib-row');
    window.__qnStage = '粘贴';
    paste('IB-KV 的美国项目还在等当地报价，明天找货代问一下 DDP 成本。\nIB-NC 的许可周五跟进激活情况，比较重要。\n约旦客户 IB-JO 已经在和承包商谈判了，记得问他需要 SR 还是 LR。\n周末有空研究一下 IB-WA 的数据导出。');
    const rows = await until(() => ibRows().length >= 4 && ibRows(), 12000);
    if (!rows) throw new Error('没拆出 4 条：' + ibRows().length);
    if (state_view() !== 'today') throw new Error('拆的时候跳走了：' + state_view());
    if (!document.querySelector('#list .t-tiles')) throw new Error('下面的列表不见了');
    const n = rows.length;
    const titles = [...rows].map((r) => r.querySelector('.ib-title').value);
    const nc = [...rows].find((r) => r.querySelector('.ib-title').value.includes('IB-NC'));
    if (!nc) throw new Error('没有 IB-NC：' + titles.join(' | '));
    if (nc.querySelector('[data-f="prio"]').value !== 'high') throw new Error('「比较重要」没标高优先级');
    if (!nc.querySelector('.ib-due') || !nc.querySelector('.ib-due').value) throw new Error('周五没认出时间');
    // 改第一条的标题，去掉最后一条
    const t0 = rows[0].querySelector('.ib-title');
    t0.value = '核算 IB-KV 项目 DDP 成本';
    t0.dispatchEvent(new Event('input', { bubbles: true }));
    rows[n - 1].querySelector('[data-act="ib-pick"]').click();
    await settle(200);
    const save = box().querySelector('[data-act="ib-save"]');
    if (!save.textContent.includes(String(n - 1))) throw new Error('保存按钮的条数不对：' + save.textContent);
    window.__qnStage = '保存';
    save.click();
    if (!(await until(() => !box().querySelector('.inbox')))) throw new Error('保存后没收起来');
    const all = await items('all');
    if (!all.some((x) => x.title === '核算 IB-KV 项目 DDP 成本')) throw new Error('改的标题没保存');
    if (all.some((x) => x.title.includes('IB-WA'))) throw new Error('去掉的那条也保存了');
    const saved = all.filter((x) => /IB-(KV|NC|JO)/.test(x.title));
    if (saved.length !== n - 1) throw new Error('保存的条数不对：' + saved.length);
    // 撤销（提示气泡上的按钮）：删掉刚保存的，拆好的回来
    window.__qnStage = '撤销';
    const undo = await until(() => document.querySelector('#toast .toast-btn'));
    if (!undo) throw new Error('没有撤销按钮');
    undo.click();
    await until(() => ibRows().length === n);
    if ((await items('all')).some((x) => /IB-(KV|NC|JO)/.test(x.title))) throw new Error('撤销后还在');
    if (ibRows().length !== n) throw new Error('撤销后拆好的没回来');
    // 不要了：收起
    box().querySelector('.ib-foot [data-act="ib-close"]').click();
    if (!(await until(() => !box().querySelector('.inbox')))) throw new Error('点「不要了」没收起');
    // 在别的页面（周计划）用快捷键记录框拆：回到今天、在输入框下面拆开
    document.querySelector('#side .nav[data-view="plan"]').click();
    await settle(500);
    window.__qnStage = '记录框';
    await invoke('open_inbox', { text: 'Hi Amy,\n明天把 IB-PI 的 PI 发给客户\n周五前确认 IB-SH 的发货日期\nThanks' });
    const r2 = await until(() => state_view() === 'today' && ibRows().length === 2, 10000);
    if (!r2) throw new Error('记录框过来的没有拆开：' + state_view() + ' ' + ibRows().length);
    press(box().querySelector('#ib-text'), 'Escape');
    if (!(await until(() => !box().querySelector('.inbox')))) throw new Error('Esc 没收起');
    await settle(400);
    return titles.join(' | ');
  });
  await step('0.24 日报、周报：完成的、跟进的都写进去，能翻页、能复制', async () => {
    const td = ymd(new Date());
    const a = await invoke('add_item', { raw: '今天给 RP-DONE 报价', onDate: null });
    await invoke('complete_item', { id: a.id });
    const b = await invoke('add_item', { raw: '今天 RP-FU 发货', onDate: null });
    const n = new Date(Date.now() + 3 * 86400000);
    await invoke('follow_up', { id: b.id, next: `${ymd(n)} 09:00:00`, text: '采购说三天后到仓' });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    const btn = await until(() => document.querySelector('#head [data-act="open-report"]'));
    if (!btn) throw new Error('今天页没有「写日报」');
    btn.click();
    const ta = await until(() => document.querySelector('#list .rp-text'));
    if (!ta) throw new Error('日报页没打开');
    const t = ta.value;
    if (!t.startsWith('工作日报')) throw new Error('不是日报：' + t.slice(0, 40));
    if (!t.includes('RP-DONE') || !t.includes('RP-FU 发货：采购说三天后到仓')) throw new Error('日报里没有完成的或跟进的：' + t);
    // 周报
    document.querySelector('#head [data-act="rp-kind"][data-kind="week"]').click();
    await until(() => document.querySelector('#list .rp-text') && document.querySelector('#list .rp-text').value.startsWith('工作周报'));
    const w = document.querySelector('#list .rp-text').value;
    if (!w.startsWith('工作周报') || !w.includes('RP-DONE')) throw new Error('周报不对：' + w.slice(0, 80));
    // 往前翻一周，再回到本周
    const sub0 = document.querySelector('#head .sub').textContent;
    document.querySelector('#head [data-act="rp-go"][title^="上一"]').click();
    await until(() => document.querySelector('#head .sub') && document.querySelector('#head .sub').textContent !== sub0);
    if (!document.querySelector('#head [data-act="rp-go"][data-date=""]')) throw new Error('往前翻后没有「本周」');
    document.querySelector('#head [data-act="rp-go"][data-date=""]').click();
    await until(() => document.querySelector('#head .sub').textContent === sub0);
    // 改一改再复制
    const ta2 = document.querySelector('#list .rp-text');
    ta2.value = ta2.value + '\n（补充）';
    ta2.dispatchEvent(new Event('input', { bubbles: true }));
    document.querySelector('#list [data-act="rp-copy"]').click();
    await settle(400);
    const toastEl = document.getElementById('toast');
    if (!toastEl.textContent.includes('复制')) throw new Error('没有复制提示：' + toastEl.textContent);
    await invoke('delete_items', { ids: [a.id, b.id] });
    document.querySelector('#side .nav[data-view="today"]').click();
    await settle(400);
    return `${td} 日报 ${t.split('\n').length} 行`;
  });
  await step('list rendered', async () => {
    const n = document.querySelectorAll('#list .item').length;
    if (!n) throw new Error('列表没显示');
    return n;
  });
  // 检查更新要连 GitHub，网络不稳时不算失败，只记录结果
  try {
    const u = await withTimeout(invoke('check_update'), 40000, 'check_update');
    log.push('· check_update ' + (u ? u.version : '已是最新'));
  } catch (e) {
    log.push('· check_update 失败（不影响）：' + e);
  }
  const errs = window.__qnErrors || [];
  log.push('页面错误：' + (errs.length ? errs.join(' | ') : '无'));
  if (errs.length) ok = false;
  await invoke('selftest_report', { ok, log: log.join('\n') });
})();
