// 只在 CI 自检时运行：逐个调用后台命令、模拟在界面上操作，把结果报告给后台写入文件
(async () => {
  const { invoke } = window.__TAURI__.core;
  const withTimeout = (p, ms, name) =>
    Promise.race([p, new Promise((_, rej) => setTimeout(() => rej(new Error('超时：' + name)), ms))]);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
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
    try {
      const r = await withTimeout(fn(), 10000, name);
      log.push(`✓ ${name} ${Date.now() - t}ms ${r ?? ''}`);
    } catch (e) {
      ok = false;
      log.push(`✗ ${name}: ${e}`);
    }
  };
  const press = (el, key) => el.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
  const items = (view) => invoke('list_items', { view, category: null, query: null });

  await step('ping_async', () => invoke('ping_async'));
  await step('ping_sync', () => invoke('ping_sync'));
  await step('get_settings', async () => (await invoke('get_settings')).hotkey);
  await step('counts', async () => JSON.stringify(await invoke('counts')));
  await step('preview_item', async () => {
    const p = await invoke('preview_item', { raw: '提醒我 L-SLA-261126-FT 得发货了', onDate: null });
    if (p.kind !== 'none') throw new Error('没写时间应该放进稍后处理，实际：' + JSON.stringify(p));
    return 'later';
  });
  await step('没写时间 → 稍后处理', async () => {
    const it = await invoke('add_item', { raw: '提醒我 L-SLA-261126-FT 得发货了' });
    if (!(await items('later')).some((i) => i.id === it.id)) throw new Error('稍后处理里没有');
    return it.kind;
  });
  // 模拟在主窗口输入框里记一条、按回车：应该跳到「接下来」并高亮这条
  await step('输入框回车 → 跳到接下来', async () => {
    const q = document.getElementById('quick');
    q.value = '明天下午3点 AE-HPC 跟进';
    press(q, 'Enter');
    await sleep(1500);
    const active = document.querySelector('#side .nav.active');
    if (!active || active.dataset.view !== 'upcoming') throw new Error('没有跳到接下来，当前：' + (active && active.textContent));
    const el = [...document.querySelectorAll('#list .item')].find((e) => e.textContent.includes('AE-HPC'));
    if (!el) throw new Error('列表里没有刚记的');
    return '高亮：' + el.classList.contains('flash');
  });
  let id = null;
  await step('点标题直接改', async () => {
    const el = [...document.querySelectorAll('#list .item')].find((e) => e.textContent.includes('AE-HPC'));
    id = Number(el.dataset.id);
    el.querySelector('.title').click();
    await sleep(300);
    const inp = document.querySelector('#list .title-input');
    if (!inp) throw new Error('没有出现输入框');
    inp.value = 'AE-HPC 跟进报价';
    press(inp, 'Enter');
    await sleep(600);
    const it = (await items('upcoming')).find((i) => i.id === id);
    if (it.title !== 'AE-HPC 跟进报价') throw new Error('标题没改成：' + it.title);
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
    await sleep(500);
    return c.join('、');
  });
  await step('sidebar', async () => {
    const n = document.querySelectorAll('#side .nav').length;
    if (!n) throw new Error('左栏是空的');
    return n;
  });
  await step('设置页', async () => {
    document.querySelector('#side .nav[data-view="settings"]').click();
    await sleep(600);
    if (!document.querySelector('#list .settings #s-model')) throw new Error('设置页没显示');
    document.querySelector('#side .nav[data-view="today"]').click();
    await sleep(600);
    return 'ok';
  });
  await step('回顾页', async () => {
    document.querySelector('#side .streak-card').click();
    await sleep(800);
    const cells = document.querySelectorAll('#list .heat.big .hc[data-d]').length;
    if (!cells) throw new Error('热力图没显示');
    if (document.querySelectorAll('#list .tiles .tile').length !== 4) throw new Error('统计卡片不对');
    const s = await invoke('stats', { start: ymd(new Date()) });
    if (!s.recorded_today || s.streak < 1) throw new Error('今天记过了，连续天数应该至少 1：' + JSON.stringify(s));
    document.querySelector('#side .nav[data-view="today"]').click();
    await sleep(600);
    return `${cells} 格，连续 ${s.streak} 天`;
  });
  await step('打勾完成 → 撤销', async () => {
    const el = document.querySelector('#list .item:not(.done)');
    if (!el) throw new Error('今天没有可完成的');
    const cid = Number(el.dataset.id);
    el.querySelector('.check').click();
    await sleep(1400);
    const t = document.getElementById('toast');
    if (t.classList.contains('hidden') || !t.textContent.includes('今天')) throw new Error('没有完成提示：' + t.textContent);
    if (!(await items('done')).some((i) => i.id === cid)) throw new Error('没有完成');
    const cheer = !!document.querySelector('#list .empty.cheer');
    t.querySelector('.toast-btn').click();
    await sleep(900);
    if ((await items('done')).some((i) => i.id === cid)) throw new Error('撤销后还是完成状态');
    if (!document.querySelector(`#list .item[data-id="${cid}"]`)) throw new Error('撤销后列表里没有');
    return (cheer ? '清空庆祝 ✓ ' : '') + t.textContent;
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
