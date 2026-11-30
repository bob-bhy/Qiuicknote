// ---------- 农历、节气、节日、法定节假日（日历视图用） ----------
// 农历按天文算法自己算（系统自带的中国历法在朔日靠近半夜时会差一天，比如 2027 年春节）；
// 法定节假日和调休上班日由后台给（软件自带一份，每天到 GitHub 取最新的）。

const LUNAR_DAYS = ['初一', '初二', '初三', '初四', '初五', '初六', '初七', '初八', '初九', '初十',
  '十一', '十二', '十三', '十四', '十五', '十六', '十七', '十八', '十九', '二十',
  '廿一', '廿二', '廿三', '廿四', '廿五', '廿六', '廿七', '廿八', '廿九', '三十'];
const LUNAR_MONTH_NO = { 正月: 1, 一月: 1, 二月: 2, 三月: 3, 四月: 4, 五月: 5, 六月: 6, 七月: 7, 八月: 8, 九月: 9, 十月: 10, 冬月: 11, 十一月: 11, 腊月: 12, 十二月: 12 };
const LUNAR_MONTH_NAME = ['', '正月', '二月', '三月', '四月', '五月', '六月', '七月', '八月', '九月', '十月', '冬月', '腊月'];

// 某天的农历：{ m: 1-12, leap, d: 1-30 }
function lunarOf(date) {
  try { return lunarCalc(date); } catch (e) { return null; }
}
function lunarLabel(l) {
  return `${l.leap ? '闰' : ''}${LUNAR_MONTH_NAME[l.m]}${LUNAR_DAYS[l.d - 1]}`;
}

// 二十四节气：按太阳视黄经算（Meeus 简化公式，误差十几分钟），这一天北京时间里黄经跨过 15° 的整数倍就是节气
const TERM_NAMES = ['春分', '清明', '谷雨', '立夏', '小满', '芒种', '夏至', '小暑', '大暑', '立秋', '处暑', '白露',
  '秋分', '寒露', '霜降', '立冬', '小雪', '大雪', '冬至', '小寒', '大寒', '立春', '雨水', '惊蛰'];
function sunLongitude(ms) {
  const T = (ms / 86400000 + 2440587.5 - 2451545.0 + 69 / 86400) / 36525;
  const rad = Math.PI / 180;
  const L0 = 280.46646 + 36000.76983 * T + 0.0003032 * T * T;
  const M = (357.52911 + 35999.05029 * T - 0.0001537 * T * T) * rad;
  const C = (1.914602 - 0.004817 * T - 0.000014 * T * T) * Math.sin(M) + (0.019993 - 0.000101 * T) * Math.sin(2 * M) + 0.000289 * Math.sin(3 * M);
  const lon = L0 + C - 0.00569 - 0.00478 * Math.sin((125.04 - 1934.136 * T) * rad);
  return ((lon % 360) + 360) % 360;
}
function solarTerm(date) {
  // 北京时间这一天的 0 点到 24 点
  const start = Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) - 8 * 3600000;
  const a = sunLongitude(start);
  let b = sunLongitude(start + 86400000);
  if (b < a) b += 360;
  const k = Math.floor(b / 15);
  return k * 15 > a ? TERM_NAMES[k % 24] : '';
}

// 农历：按天文算法（Meeus 朔日 + 太阳视黄经），按北京时间定日，规则同《农历的编算和颁行》
const DAY_MS = 86400000;
function newMoonMs(k) {
  const rad = Math.PI / 180;
  const T = k / 1236.85;
  let jde = 2451550.09766 + 29.530588861 * k + 0.00015437 * T * T - 0.00000015 * T ** 3 + 0.00000000073 * T ** 4;
  const E = 1 - 0.002516 * T - 0.0000074 * T * T;
  const M = (2.5534 + 29.1053567 * k - 0.0000014 * T * T - 0.00000011 * T ** 3) * rad;
  const Mp = (201.5643 + 385.81693528 * k + 0.0107582 * T * T + 0.00001238 * T ** 3 - 0.000000058 * T ** 4) * rad;
  const F = (160.7108 + 390.67050284 * k - 0.0016118 * T * T - 0.00000227 * T ** 3 + 0.000000011 * T ** 4) * rad;
  const O = (124.7746 - 1.56375588 * k + 0.0020672 * T * T + 0.00000215 * T ** 3) * rad;
  const s = Math.sin;
  jde += -0.4072 * s(Mp) + 0.17241 * E * s(M) + 0.01608 * s(2 * Mp) + 0.01039 * s(2 * F) + 0.00739 * E * s(Mp - M)
    - 0.00514 * E * s(Mp + M) + 0.00208 * E * E * s(2 * M) - 0.00111 * s(Mp - 2 * F) - 0.00057 * s(Mp + 2 * F)
    + 0.00056 * E * s(2 * Mp + M) - 0.00042 * s(3 * Mp) + 0.00042 * E * s(M + 2 * F) + 0.00038 * E * s(M - 2 * F)
    - 0.00024 * E * s(2 * Mp - M) - 0.00017 * s(O) - 0.00007 * s(Mp + 2 * M) + 0.00004 * s(2 * Mp - 2 * F)
    + 0.00004 * s(3 * M) + 0.00003 * s(Mp + M - 2 * F) + 0.00003 * s(2 * Mp + 2 * F) - 0.00003 * s(Mp + M + 2 * F)
    + 0.00003 * s(Mp - M + 2 * F) - 0.00002 * s(Mp - M - 2 * F) - 0.00002 * s(3 * Mp + M) + 0.00002 * s(4 * Mp);
  const A = [[299.77, 0.107408, 0.000325], [251.88, 0.016321, 0.000165], [251.83, 26.651886, 0.000164], [349.42, 36.412478, 0.000126],
    [84.66, 18.206239, 0.00011], [141.74, 53.303771, 0.000062], [207.14, 2.453732, 0.00006], [154.84, 7.30686, 0.000056],
    [34.52, 27.261239, 0.000047], [207.19, 0.121824, 0.000042], [291.34, 1.844379, 0.00004], [161.72, 24.198154, 0.000037],
    [239.56, 25.513099, 0.000035], [331.55, 3.592518, 0.000023]];
  A.forEach(([a, b, c], i) => { jde += c * s((a + b * k - (i === 0 ? 0.009173 * T * T : 0)) * rad); });
  return (jde - 2440587.5) * DAY_MS - 69000;
}
const bjDay = (ms) => Math.floor((ms + 8 * 3600000) / DAY_MS);
// 某个北京日（含）之前最近的朔日
function newMoonOnOrBefore(dn) {
  let k = Math.floor((dn * DAY_MS - 946728000000) / (29.530588861 * DAY_MS)) + 2;
  while (bjDay(newMoonMs(k)) > dn) k--;
  return { k, day: bjDay(newMoonMs(k)) };
}
const sunLon = (ms) => sunLongitude(ms);
const dayStart = (dn) => dn * DAY_MS - 8 * 3600000; // 北京日 0 点的 UTC 毫秒
// 冬至那天（北京日）
function winterSolstice(y) {
  for (let dn = Math.floor(Date.UTC(y, 11, 19) / DAY_MS); ; dn++) {
    if (sunLon(dayStart(dn)) < 270 && sunLon(dayStart(dn + 1)) >= 270) return dn;
  }
}
// 从 a 日到 b 日（不含）之间有没有中气（太阳黄经跨过 30° 的整数倍）
function hasZhongqi(a, b) {
  const x = sunLon(dayStart(a));
  let y = sunLon(dayStart(b));
  if (y < x) y += 360;
  return Math.floor(y / 30) > Math.floor(x / 30);
}
const cycles = new Map();
// 从某年冬至所在月（十一月）开始的一轮：每个月的开始日、月份、是否闰月
function cycle(y) {
  if (cycles.has(y)) return cycles.get(y);
  const a = newMoonOnOrBefore(winterSolstice(y));
  const b = newMoonOnOrBefore(winterSolstice(y + 1));
  const starts = [];
  for (let k = a.k; k <= b.k; k++) starts.push(bjDay(newMoonMs(k)));
  const leapYear = starts.length === 14; // 两个十一月之间有 13 个月
  const months = [];
  let m = 11;
  let leapDone = false;
  for (let i = 0; i < starts.length - 1; i++) {
    let leap = false;
    if (i > 0) {
      if (leapYear && !leapDone && !hasZhongqi(starts[i], starts[i + 1])) { leap = true; leapDone = true; }
      else m = m % 12 + 1;
    }
    months.push({ start: starts[i], end: starts[i + 1], m, leap });
  }
  cycles.set(y, months);
  return months;
}
function lunarCalc(date) {
  const dn = Math.floor(Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / DAY_MS);
  let y = date.getFullYear();
  let ms = cycle(y);
  if (dn < ms[0].start) ms = cycle(y - 1);
  const mo = ms.find((x) => dn >= x.start && dn < x.end);
  if (!mo) return null;
  return { m: mo.m, leap: mo.leap, d: dn - mo.start + 1 };
}

const SOLAR_FEST = {
  '1-1': '元旦', '2-14': '情人节', '3-8': '妇女节', '3-12': '植树节', '5-1': '劳动节', '5-4': '青年节',
  '6-1': '儿童节', '7-1': '建党节', '8-1': '建军节', '9-10': '教师节', '10-1': '国庆节', '12-24': '平安夜', '12-25': '圣诞节',
};
const LUNAR_FEST = {
  '1-1': '春节', '1-15': '元宵节', '2-2': '龙抬头', '5-5': '端午节', '7-7': '七夕', '7-15': '中元节',
  '8-15': '中秋节', '9-9': '重阳节', '12-8': '腊八节', '12-23': '小年',
};

// 法定节假日：{ off: { 'YYYY-MM-DD': '春节' }, work: { … } }
let HOLIDAYS = { off: {}, work: {} };
async function loadHolidays() {
  try {
    const j = JSON.parse(await invoke('holidays'));
    HOLIDAYS = { off: j.off || {}, work: j.work || {}, years: j.years || [] };
  } catch (e) { /* 取不到就不显示「休」「班」 */ }
}
listen('holidays-changed', async () => { await loadHolidays(); if (state.view === 'calendar' && !state.query) renderCalendar(); });

// 日历格子里的一天：小字（节日 > 节气 > 农历）、是否节日（标颜色）、休 / 班
function dayInfo(date) {
  const key = ymd(date);
  const l = lunarOf(date);
  let fest = SOLAR_FEST[`${date.getMonth() + 1}-${date.getDate()}`] || '';
  if (l && !l.leap) {
    fest = LUNAR_FEST[`${l.m}-${l.d}`] || fest;
    // 除夕：明天是正月初一
    if (l.m === 12 && l.d >= 29) {
      const n = lunarOf(new Date(date.getFullYear(), date.getMonth(), date.getDate() + 1));
      if (n && n.m === 1 && n.d === 1) fest = '除夕';
    }
  }
  const term = solarTerm(date);
  if (!fest && term === '清明') fest = '清明';
  let text = fest || term;
  if (!text && l) text = l.d === 1 ? `${l.leap ? '闰' : ''}${LUNAR_MONTH_NAME[l.m]}` : LUNAR_DAYS[l.d - 1];
  const off = HOLIDAYS.off[key];
  const work = HOLIDAYS.work[key];
  return {
    text, fest: !!fest, term: !fest && !!term,
    lunar: l ? lunarLabel(l) : '', festName: fest || term,
    off: off || '', work: work || '',
  };
}

// 选中那天的标题后面：农历、节日、放假还是调休上班
function dayInfoLine(date) {
  const i = dayInfo(date);
  const bits = [];
  if (i.lunar) bits.push('农历' + i.lunar);
  if (i.festName) bits.push(i.festName);
  if (i.off) bits.push(`${i.off}放假`);
  if (i.work) bits.push(`${i.work}调休，要上班`);
  return bits.join(' · ');
}
