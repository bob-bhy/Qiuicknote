// ---------- 语音记一条：录成 16kHz 单声道 WAV，交给后台转文字（主窗口和快捷键输入框共用） ----------
// 用到各窗口自己定义的 invoke，以及 util.js 里的 icon

const VOICE_NO_KEY = '语音转文字要用 OpenAI、智谱、通义千问或 Gemini 的 Key（DeepSeek 不支持语音），在设置里填一家就行。也可以用系统自带的听写：Windows 按 Win+H，Mac 按两下 Fn 键。';

const Voice = (() => {
  const RATE = 16000;
  const MAX = 30; // 一句话最多录 30 秒
  let rec = null;

  async function start() {
    if (rec) return;
    const fake = await invoke('fake_mic').catch(() => false);
    const r = { chunks: [], t0: Date.now(), fake, rate: RATE, level: 0 };
    if (!fake) {
      if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
        const e = new Error('这台电脑上的窗口用不了麦克风');
        e.name = 'NoMedia';
        throw e;
      }
      r.stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true } });
      const AC = window.AudioContext || window.webkitAudioContext;
      r.ctx = new AC();
      if (r.ctx.state === 'suspended') await r.ctx.resume().catch(() => {});
      r.rate = r.ctx.sampleRate;
      r.src = r.ctx.createMediaStreamSource(r.stream);
      r.proc = r.ctx.createScriptProcessor(4096, 1, 1);
      r.proc.onaudioprocess = (e) => {
        const d = e.inputBuffer.getChannelData(0);
        r.chunks.push(new Float32Array(d));
        let s = 0;
        for (let i = 0; i < d.length; i += 8) s += d[i] * d[i];
        r.level = Math.min(1, Math.sqrt(s / (d.length / 8)) * 6);
      };
      r.src.connect(r.proc);
      r.proc.connect(r.ctx.destination);
    }
    rec = r;
  }

  function release(r) {
    try { if (r.proc) r.proc.disconnect(); if (r.src) r.src.disconnect(); } catch (e) { /* 已经断开 */ }
    if (r.stream) r.stream.getTracks().forEach((t) => t.stop());
    if (r.ctx) r.ctx.close().catch(() => {});
  }

  function concat(chunks) {
    const n = chunks.reduce((a, c) => a + c.length, 0);
    const out = new Float32Array(n);
    let o = 0;
    for (const c of chunks) { out.set(c, o); o += c.length; }
    return out;
  }

  // 降到 16kHz：每段取平均
  function downsample(x, from, to) {
    if (from === to) return x;
    const ratio = from / to;
    const n = Math.floor(x.length / ratio);
    const out = new Float32Array(n);
    for (let i = 0; i < n; i++) {
      const a = Math.floor(i * ratio);
      const b = Math.min(x.length, Math.floor((i + 1) * ratio));
      let s = 0;
      for (let j = a; j < b; j++) s += x[j];
      out[i] = b > a ? s / (b - a) : 0;
    }
    return out;
  }

  function encodeWav(samples, rate) {
    const buf = new ArrayBuffer(44 + samples.length * 2);
    const v = new DataView(buf);
    const str = (o, s) => { for (let i = 0; i < s.length; i++) v.setUint8(o + i, s.charCodeAt(i)); };
    str(0, 'RIFF'); v.setUint32(4, 36 + samples.length * 2, true); str(8, 'WAVE');
    str(12, 'fmt '); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
    v.setUint32(24, rate, true); v.setUint32(28, rate * 2, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true);
    str(36, 'data'); v.setUint32(40, samples.length * 2, true);
    for (let i = 0; i < samples.length; i++) {
      const s = Math.max(-1, Math.min(1, samples[i]));
      v.setInt16(44 + i * 2, s < 0 ? s * 0x8000 : s * 0x7fff, true);
    }
    return new Uint8Array(buf);
  }

  function base64(bytes) {
    let s = '';
    for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(s);
  }

  // 结束录音，返回 WAV 的 base64
  function stop() {
    const r = rec;
    rec = null;
    if (!r) return null;
    release(r);
    let samples;
    if (r.fake) {
      // 没有麦克风时（自测、演示）：按录了多久生成一段提示音
      const n = Math.round(((Date.now() - r.t0) / 1000) * RATE);
      samples = new Float32Array(n);
      for (let i = 0; i < n; i++) samples[i] = 0.3 * Math.sin((2 * Math.PI * 440 * i) / RATE);
    } else {
      samples = downsample(concat(r.chunks), r.rate, RATE);
    }
    return base64(encodeWav(samples, RATE));
  }

  function cancel() {
    const r = rec;
    rec = null;
    if (r) release(r);
  }

  return {
    start, stop, cancel, encodeWav, MAX,
    get on() { return !!rec; },
    get seconds() { return rec ? (Date.now() - rec.t0) / 1000 : 0; },
    get level() { return rec ? (rec.fake ? 0.3 + 0.3 * Math.abs(Math.sin(Date.now() / 180)) : rec.level) : 0; },
  };
})();

function micError(e) {
  const n = e && e.name;
  if (n === 'NotAllowedError' || n === 'SecurityError') {
    return IS_MAC
      ? '没有麦克风权限：打开「系统设置 → 隐私与安全性 → 麦克风」，勾上 QuickNote 再试。'
      : '没有麦克风权限：打开「设置 → 隐私和安全性 → 麦克风」，打开「允许桌面应用访问麦克风」再试。';
  }
  if (n === 'NotFoundError' || n === 'OverconstrainedError') return '没找到麦克风，插上耳机或麦克风再试。';
  if (n === 'NotReadableError') return '麦克风被别的程序占用了，关掉它再试。';
  if (n === 'NoMedia') return '这个窗口用不了麦克风（请把这句话截图发给开发者）。先用系统自带的听写也行：Windows 按 Win+H，Mac 按两下 Fn 键。';
  return '用不了麦克风：' + ((e && e.message) || e);
}

// btn：话筒按钮。opt.onText(text) 转好的文字；opt.onState(state, msg)：idle / rec / busy / err
function voiceButton(btn, opt) {
  let timer = null;
  let busy = false;
  let starting = false;
  btn.innerHTML = icon('mic') + '<span class="lv"></span>';
  const fmt = (s) => `0:${String(Math.floor(s)).padStart(2, '0')}`;

  function tick() {
    const s = Voice.seconds;
    btn.style.setProperty('--lv', Voice.level.toFixed(2));
    if (s >= Voice.MAX) return finish();
    opt.onState('rec', `正在听 ${fmt(s)} · 说完点话筒或按回车 · Esc 取消`);
  }

  async function begin() {
    if (busy) return;
    const who = await invoke('voice_ready').catch(() => null);
    if (!who) return opt.onState('err', VOICE_NO_KEY);
    starting = true;
    try {
      await Voice.start();
    } catch (e) {
      return opt.onState('err', micError(e));
    } finally {
      starting = false;
    }
    btn.classList.add('on');
    btn.title = '说完了，点一下结束';
    tick();
    timer = setInterval(tick, 120);
  }

  async function finish() {
    if (!Voice.on) return;
    clearInterval(timer);
    btn.classList.remove('on');
    btn.title = btn.dataset.title;
    const audio = Voice.stop();
    busy = true;
    btn.classList.add('busy');
    opt.onState('busy', '正在转成文字…');
    try {
      const text = await invoke('transcribe', { audio });
      opt.onState('idle');
      opt.onText(text);
    } catch (e) {
      opt.onState('err', String(e));
    } finally {
      busy = false;
      btn.classList.remove('busy');
    }
  }

  function cancel() {
    if (!Voice.on) return false;
    clearInterval(timer);
    Voice.cancel();
    btn.classList.remove('on');
    btn.title = btn.dataset.title;
    opt.onState('idle');
    return true;
  }

  btn.dataset.title = btn.title;
  // 不抢输入框的焦点，回车、Esc 照样能用
  btn.addEventListener('mousedown', (e) => e.preventDefault());
  btn.addEventListener('click', () => (Voice.on ? finish() : begin()));
  return {
    finish, cancel,
    get recording() { return Voice.on; },
    get busy() { return busy; },
    // 正在开麦克风（第一次系统会弹窗问权限）、录音或转文字
    get active() { return starting || Voice.on || busy; },
  };
}
