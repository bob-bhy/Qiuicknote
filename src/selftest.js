// 只在 CI 自检时运行：逐个调用后台命令，把结果报告给后台写入文件
(async () => {
  const { invoke } = window.__TAURI__.core;
  const withTimeout = (p, ms, name) =>
    Promise.race([p, new Promise((_, rej) => setTimeout(() => rej(new Error('超时：' + name)), ms))]);
  let on = false;
  try { on = await withTimeout(invoke('selftest_mode'), 15000, 'selftest_mode'); } catch (e) { return; }
  if (!on) return;
  const log = [];
  let ok = true;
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
  log.push('userAgent: ' + navigator.userAgent);
  // 等主窗口初始化完（和真实使用一样，界面出来以后才会记待办）
  for (let i = 0; i < 75 && !window.__qnReady; i++) await new Promise((r) => setTimeout(r, 200));
  log.push(window.__qnReady ? '主窗口已就绪' : '✗ 主窗口 15 秒内没有初始化完');
  if (!window.__qnReady) ok = false;
  await step('ping_async', () => invoke('ping_async'));
  await step('ping_sync', () => invoke('ping_sync'));
  await step('get_settings', async () => (await invoke('get_settings')).hotkey);
  await step('counts', async () => JSON.stringify(await invoke('counts')));
  let added = null;
  await step('add_item', async () => (added = await invoke('add_item', { raw: '提醒我 L-SLA-261126-FT 得发货了' })).due_at);
  await step('toggle_pin', async () => {
    if (!(await invoke('toggle_pin', { id: added.id }))) throw new Error('没能置顶');
    return 'pinned';
  });
  await step('list_range', async () => {
    const d = new Date();
    const ymd = (x) => `${x.getFullYear()}-${String(x.getMonth() + 1).padStart(2, '0')}-${String(x.getDate()).padStart(2, '0')}`;
    const l = await invoke('list_range', { start: ymd(d), end: ymd(new Date(d.getTime() + 2 * 86400000)) });
    if (!l.some((i) => i.id === added.id)) throw new Error('日历里没有刚记的');
    return l.length;
  });
  await step('list_items', async () => {
    const l = await invoke('list_items', { view: 'today', category: null, query: null });
    if (!l.some((i) => i.raw.includes('L-SLA-261126-FT'))) throw new Error('列表里没有刚记的');
    return l.length;
  });
  await new Promise((r) => setTimeout(r, 2000));
  await step('sidebar', async () => {
    const n = document.querySelectorAll('#side .nav').length;
    if (!n) throw new Error('左栏是空的');
    return n;
  });
  await step('list rendered', async () => {
    const n = document.querySelectorAll('#list .card').length;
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
