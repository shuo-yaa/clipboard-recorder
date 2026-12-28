"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const LINE_H = 16;
const HEAD_H = 15;
const THUMB_H = 62;
const GAP = 6;
const TOP_PAD = 8;
const THUMB_LIMIT = 120;
const OVERSCAN = 3;

const searchEl = document.getElementById("search");
const clearSearchEl = document.getElementById("clear-search");
const pinBtn = document.getElementById("pin-btn");
const wrapEl = document.getElementById("list-wrap");
const trackEl = document.getElementById("track");
const cardsEl = document.getElementById("cards");
const emptyEl = document.getElementById("empty");
const statusEl = document.getElementById("status");
const clearBtn = document.getElementById("clear-btn");
const settingsBtn = document.getElementById("settings-btn");
const ctxEl = document.getElementById("ctxmenu");
const modalMaskEl = document.getElementById("modal-mask");
const modalEl = document.getElementById("modal");

const S = {
  ready: false,
  init: null,
  charW: 12,
  cw: 0,
  query: "",
  meta: { gen: 0, total: 0, shown: 0, max_items: 500, heights: [] },
  heights: [],
  starts: [],
  contentH: 0,
  cards: null,
  firstCards: [],
  bodyRaw: null,
  bodyGen: 0,
  nodes: new Map(),
  thumbCache: new Map(),
  thumbPending: new Map(),
  toastTimer: null,
  modal: null,
  ctxItem: null,
  ctxCard: null,
  reloadBusy: false,
  reloadNext: null,
  viewSeq: 0,
  resizeTimer: 0,
};

function pad2(n) {
  return n < 10 ? "0" + n : "" + n;
}

function fmtTime(ts) {
  const d = new Date(ts * 1000);
  const n = new Date();
  const hm = pad2(d.getHours()) + ":" + pad2(d.getMinutes());
  if (
    d.getFullYear() === n.getFullYear() &&
    d.getMonth() === n.getMonth() &&
    d.getDate() === n.getDate()
  ) {
    return hm + ":" + pad2(d.getSeconds());
  }
  const yest = new Date(n.getFullYear(), n.getMonth(), n.getDate() - 1);
  if (
    d.getFullYear() === yest.getFullYear() &&
    d.getMonth() === yest.getMonth() &&
    d.getDate() === yest.getDate()
  ) {
    return "昨天 " + hm;
  }
  if (d.getFullYear() === n.getFullYear()) {
    return pad2(d.getMonth() + 1) + "-" + pad2(d.getDate()) + " " + hm;
  }
  return d.getFullYear() + "-" + pad2(d.getMonth() + 1) + "-" + pad2(d.getDate()) + " " + hm;
}

function measureCharW() {
  const span = document.createElement("span");
  span.textContent = "汉";
  span.style.cssText =
    'position:absolute;visibility:hidden;left:-9999px;top:0;white-space:nowrap;font:12px "Microsoft YaHei UI","Microsoft YaHei",sans-serif;';
  document.body.appendChild(span);
  const w = span.getBoundingClientRect().width;
  span.remove();
  return w > 0 ? w : 12;
}

function currentCw() {
  const w = wrapEl.clientWidth;
  return w > 50 ? w : 470;
}

/* ---------- 状态栏 ---------- */
function baseStatusText() {
  const m = S.meta;
  if (S.query) {
    return "匹配 " + m.shown + " 条 / 共 " + m.total + " 条 · 上限 " + m.max_items + " 条";
  }
  return "共 " + m.total + " 条 · 上限 " + m.max_items + " 条";
}

function renderStatusBase() {
  statusEl.classList.remove("accent");
  statusEl.textContent = baseStatusText();
}

function toast(msg) {
  if (S.toastTimer) clearTimeout(S.toastTimer);
  statusEl.classList.add("accent");
  statusEl.textContent = msg;
  S.toastTimer = setTimeout(() => {
    S.toastTimer = null;
    renderStatusBase();
  }, 1400);
}

function updateEmpty() {
  if (!S.meta || S.heights.length === 0) {
    emptyEl.hidden = false;
    emptyEl.textContent = S.query
      ? "当前搜索无结果"
      : "复制或剪切的文字、图片会自动出现在这里";
  } else {
    emptyEl.hidden = true;
  }
}

/* ---------- 缩略图：原始字节 + Blob URL + LRU ---------- */
function touchThumb(id) {
  if (!S.thumbCache.has(id)) return null;
  const url = S.thumbCache.get(id);
  S.thumbCache.delete(id);
  S.thumbCache.set(id, url);
  return url;
}

function loadThumb(id, img) {
  const hit = touchThumb(id);
  if (hit) {
    img.src = hit;
    return;
  }
  let p = S.thumbPending.get(id);
  if (!p) {
    p = invoke("get_thumb", { id })
      .then((data) => {
        let bytes;
        if (data instanceof ArrayBuffer) bytes = new Uint8Array(data);
        else if (ArrayBuffer.isView(data)) bytes = new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
        else if (Array.isArray(data)) bytes = new Uint8Array(data);
        if (!bytes || bytes.byteLength === 0) return null;
        const url = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
        S.thumbCache.set(id, url);
        while (S.thumbCache.size > THUMB_LIMIT) {
          const first = S.thumbCache.keys().next().value;
          const old = S.thumbCache.get(first);
          S.thumbCache.delete(first);
          try {
            URL.revokeObjectURL(old);
          } catch (e) {}
        }
        return url;
      })
      .catch(() => null)
      .finally(() => S.thumbPending.delete(id));
    S.thumbPending.set(id, p);
  }
  p.then((url) => {
    if (!url) {
      if (img.isConnected) img.hidden = true;
      return;
    }
    if (img.isConnected) img.src = url;
  });
}

/* ---------- 虚拟列表 ---------- */
function lowerBound(arr, val) {
  let l = 0;
  let r = arr.length;
  while (l < r) {
    const m = (l + r) >> 1;
    if (arr[m] < val) l = m + 1;
    else r = m;
  }
  return l;
}

function visibleRange() {
  const n = S.heights.length;
  if (!n) return [0, 0];
  const top = wrapEl.scrollTop;
  const vh = wrapEl.clientHeight || 1;
  const lo = lowerBound(S.starts, top);
  const hi = lowerBound(S.starts, top + vh);
  const start = Math.max(0, lo - OVERSCAN);
  const end = Math.min(n, hi + OVERSCAN);
  return [start, end];
}

function buildCard(c, i) {
  const el = document.createElement("div");
  el.className = "card " + (c.type === "image" ? "image" : "text");
  el.dataset.id = c.id;
  el.style.left = "8px";
  el.style.width = Math.max(1, S.cw - 20) + "px";
  el.style.top = S.starts[i] + "px";
  el.style.height = S.heights[i] + "px";

  const head = document.createElement("div");
  head.className = "head";
  const badge = document.createElement("span");
  badge.className = "badge";
  badge.textContent = c.type === "image" ? "图片" : "文本";
  const tm = document.createElement("span");
  tm.className = "time";
  tm.textContent = fmtTime(c.ts);
  const right = document.createElement("span");
  right.className = "right-info";
  right.textContent =
    c.type === "image" ? (c.w != null ? c.w : "?") + "×" + (c.h != null ? c.h : "?") : c.chars + " 字符";
  head.append(badge, tm, right);
  el.appendChild(head);

  if (c.type === "image") {
    const row = document.createElement("div");
    row.className = "imgrow";
    const img = document.createElement("img");
    img.className = "thumb";
    img.alt = "";
    img.draggable = false;
    img.addEventListener("error", () => {
      img.hidden = true;
    });
    const meta = document.createElement("div");
    meta.className = "imgmeta";
    const dims = document.createElement("div");
    dims.className = "imgdims";
    dims.textContent = (c.w != null ? c.w : "?") + " × " + (c.h != null ? c.h : "?");
    meta.appendChild(dims);
    if (c.size) {
      const sz = document.createElement("div");
      sz.className = "imgsize";
      sz.textContent = c.size;
      meta.appendChild(sz);
    }
    row.append(img, meta);
    el.appendChild(row);
    loadThumb(c.id, img);
  } else {
    const p = document.createElement("div");
    p.className = "preview";
    p.textContent = c.preview;
    el.appendChild(p);
  }

  el.addEventListener("click", (e) => {
    e.stopPropagation();
    closeCtx();
    copyCard(el, c.id);
  });
  el.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    e.stopPropagation();
    openCtx(e.clientX, e.clientY, c, el);
  });
  return el;
}

/* ---------- 卡片元数据：view_open 一次性下发，滚动时同步建卡 ---------- */
const UTF8 = new TextDecoder("utf-8");

function toBytes(data) {
  if (data instanceof ArrayBuffer) return new Uint8Array(data);
  if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  if (Array.isArray(data)) return new Uint8Array(data);
  return null;
}

function decodeViewPayload(data) {
  const bytes = toBytes(data);
  if (!bytes || bytes.byteLength < 4) throw new Error("bad payload");
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const hlen = dv.getUint32(0, true);
  if (4 + hlen > bytes.byteLength) throw new Error("bad header");
  const header = JSON.parse(UTF8.decode(bytes.subarray(4, 4 + hlen)));
  const body = bytes.subarray(4 + hlen);
  return { header, body };
}

/* 解析完整卡片数组（大块）；只在首帧之后 idle 或滚动越过头部的 first 卡片时按需调用 */
function ensureCardsParsed() {
  if (S.cards || !S.bodyRaw) return;
  const raw = S.bodyRaw;
  S.bodyRaw = null;
  try {
    const arr = JSON.parse(UTF8.decode(raw));
    if (S.meta && S.meta.gen === S.bodyGen && Array.isArray(arr)) S.cards = arr;
  } catch (e) {
    S.cards = null;
  }
}

function cardAt(i) {
  if (i < 0 || i >= S.heights.length) return null;
  if (S.cards) return S.cards[i];
  if (i < S.firstCards.length) return S.firstCards[i];
  ensureCardsParsed();
  return S.cards ? S.cards[i] : null;
}

/* 首帧（窗口可见）之后再用 idle 解析完整卡片列表，不阻塞窗口可见时间 */
function scheduleBodyParseAfterPaint() {
  if (!S.bodyRaw || !S.meta || !S.meta.gen) return;
  const gen = S.meta.gen;
  const run = () => {
    if (!S.bodyRaw || !S.meta || S.meta.gen !== gen) return;
    ensureCardsParsed();
    syncVisibleCards();
  };
  const afterPaint = () => {
    if (window.requestIdleCallback) {
      window.requestIdleCallback(run, { timeout: 300 });
    } else {
      setTimeout(run, 0);
    }
  };
  if (typeof requestAnimationFrame === "function") {
    requestAnimationFrame(() => requestAnimationFrame(afterPaint));
  } else {
    afterPaint();
  }
}

function syncVisibleCards() {
  if (!S.meta || !S.meta.gen) return;
  const [start, end] = visibleRange();
  for (const [i, el] of Array.from(S.nodes)) {
    if (i < start || i >= end) {
      el.remove();
      S.nodes.delete(i);
    }
  }
  for (let i = start; i < end; i++) {
    if (S.nodes.has(i)) continue;
    const c = cardAt(i);
    if (!c) continue;
    const el = buildCard(c, i);
    cardsEl.appendChild(el);
    S.nodes.set(i, el);
  }
}

wrapEl.addEventListener("scroll", () => {
  closeCtx();
  // 卡片元数据已在内存，同步建卡（无需等待 IPC），滚动事件内直接补齐可视区
  syncVisibleCards();
});

/* ---------- 视图刷新（串行 + 保留滚动比例） ---------- */
async function doReload(opts) {
  const cw = currentCw();
  const beforeMax = Math.max(0, S.contentH - wrapEl.clientHeight);
  const frac = beforeMax > 0 ? wrapEl.scrollTop / beforeMax : 0;

  let payload;
  try {
    const raw = await invoke("view_open", {
      query: S.query,
      cw,
      charW: S.charW,
      lineH: LINE_H,
      headH: HEAD_H,
      thumbH: THUMB_H,
    });
    payload = decodeViewPayload(raw);
  } catch (e) {
    statusEl.textContent = "加载失败：" + e;
    return;
  }
  const meta = payload.header;

  S.cw = cw;
  S.meta = meta;
  S.heights = meta.heights;
  S.firstCards = Array.isArray(meta.first) ? meta.first : [];
  S.cards = null;
  S.bodyRaw = payload.body;
  S.bodyGen = meta.gen;
  S.starts = [];
  let y = TOP_PAD;
  for (const h of meta.heights) {
    S.starts.push(y);
    y += h + GAP;
  }
  S.contentH = Math.max(y, 1);
  trackEl.style.height = S.contentH + "px";

  for (const el of S.nodes.values()) el.remove();
  S.nodes.clear();
  S.viewSeq++;

  if (opts.resetScroll) {
    wrapEl.scrollTop = 0;
  } else if (opts.keepScroll) {
    const max = Math.max(0, S.contentH - wrapEl.clientHeight);
    wrapEl.scrollTop = Math.round(frac * max);
  }

  if (!S.toastTimer) renderStatusBase();
  updateEmpty();
  syncVisibleCards();
  if (S.ready) scheduleBodyParseAfterPaint();
}

function reloadView(opts) {
  opts = opts || {};
  if (S.reloadBusy) {
    if (S.reloadNext) {
      S.reloadNext = {
        keepScroll: S.reloadNext.keepScroll || !!opts.keepScroll,
        resetScroll: S.reloadNext.resetScroll || !!opts.resetScroll,
      };
    } else {
      S.reloadNext = {
        keepScroll: !!opts.keepScroll,
        resetScroll: !!opts.resetScroll,
      };
    }
    return Promise.resolve();
  }
  S.reloadBusy = true;
  const p = doReload(opts).finally(() => {
    S.reloadBusy = false;
    if (S.reloadNext) {
      const nx = S.reloadNext;
      S.reloadNext = null;
      reloadView(nx);
    }
  });
  return p;
}

/* ---------- 搜索 / 置顶 ---------- */
function updateClearBtn() {
  clearSearchEl.hidden = !S.query;
}

function onSearchInput() {
  const q = searchEl.value.trim();
  if (q === S.query) {
    updateClearBtn();
    return;
  }
  S.query = q;
  updateClearBtn();
  closeCtx();
  reloadView({ resetScroll: true });
}

searchEl.addEventListener("input", onSearchInput);
clearSearchEl.addEventListener("click", (e) => {
  e.preventDefault();
  searchEl.value = "";
  if (S.query) {
    S.query = "";
    updateClearBtn();
    closeCtx();
    reloadView({ resetScroll: true });
  } else {
    updateClearBtn();
  }
  searchEl.focus();
});
searchEl.addEventListener("focus", () => {
  closeCtx();
});

function setPinUi(on) {
  pinBtn.textContent = on ? "已置顶" : "置顶";
  pinBtn.classList.toggle("pinned", !!on);
}

pinBtn.addEventListener("click", async () => {
  try {
    const on = await invoke("toggle_pin");
    if (S.init) S.init.always_top = !!on;
    setPinUi(on);
  } catch (e) {}
});

/* ---------- 复制 / 删除 / 清空 ---------- */
async function copyCard(el, id) {
  let r;
  try {
    r = await invoke("copy_item", { id });
  } catch (e) {
    r = { ok: false, verify: String(e) };
  }
  if (r && r.ok) {
    if (el && el.isConnected) {
      el.classList.add("flash");
      setTimeout(() => {
        if (el.isConnected) el.classList.remove("flash");
      }, 700);
    }
    toast("已复制");
  } else {
    toast("复制失败");
  }
}

wrapEl.addEventListener("click", (e) => {
  if (e.target.closest && e.target.closest(".card")) return;
  closeCtx();
  toast("没有点到条目");
});

async function doDelete(id) {
  try {
    await invoke("delete_item", { id });
    toast("已删除");
  } catch (e) {
    toast("删除失败");
  }
}

function requestClear() {
  closeCtx();
  if (!S.meta || S.meta.total === 0) {
    toast("没有记录");
    return;
  }
  S.modal = { type: "clear", count: S.meta.total };
  modalEl.className = "modal-clear";
  modalEl.textContent = "";

  const msg = document.createElement("div");
  msg.className = "clear-msg";
  msg.textContent = "确定清空全部 " + S.meta.total + " 条记录？";

  const actions = document.createElement("div");
  actions.className = "clear-actions";
  const cancel = document.createElement("button");
  cancel.type = "button";
  cancel.className = "flat-btn";
  cancel.textContent = "取消";
  cancel.addEventListener("click", closeModal);
  const ok = document.createElement("button");
  ok.type = "button";
  ok.className = "flat-btn danger";
  ok.textContent = "清空";
  ok.addEventListener("click", confirmClear);
  actions.append(cancel, ok);

  modalEl.append(msg, actions);
  modalMaskEl.hidden = false;
  modalEl.focus();
}

function closeModal() {
  S.modal = null;
  modalMaskEl.hidden = true;
  modalEl.textContent = "";
  modalEl.className = "";
  setRefs.max = null;
  setRefs.err = null;
  setRefs.images = null;
  setRefs.tray = null;
  setRefs.auto = null;
}

async function confirmClear() {
  closeModal();
  try {
    await invoke("clear_all");
    toast("已清空");
  } catch (e) {
    toast("清空失败");
  }
}

clearBtn.addEventListener("click", requestClear);

/* ---------- 设置模态 ---------- */
const setRefs = { max: null, err: null, images: null, tray: null, auto: null };

function el(tag, cls, text) {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text != null) n.textContent = text;
  return n;
}

function chkRow(label, id, checked) {
  const row = el("label", "set-chk");
  const cb = document.createElement("input");
  cb.type = "checkbox";
  cb.id = id;
  cb.checked = !!checked;
  const sp = el("span", null, label);
  row.append(cb, sp);
  return { row, cb };
}

async function requestSettings() {
  closeCtx();
  if (!S.init) return;
  let auto = false;
  try {
    auto = !!(await invoke("get_autostart"));
  } catch (e) {
    auto = false;
  }
  S.modal = { type: "settings", busy: false };
  modalEl.className = "modal-settings";
  modalEl.textContent = "";

  modalEl.appendChild(el("div", "set-label", "最多保留条数"));
  const row = el("div", "set-row");
  const inp = document.createElement("input");
  inp.type = "text";
  inp.id = "set-max";
  inp.className = "num-input";
  inp.autocomplete = "off";
  inp.spellcheck = false;
  inp.value = String(S.init.max_items);
  inp.addEventListener("input", () => {
    if (setRefs.err) setRefs.err.hidden = true;
  });
  row.append(inp, el("span", "set-inline-hint", "条  (10 - 5000)"));
  modalEl.appendChild(row);
  const err = el("div", "set-err", "请输入数字");
  err.hidden = true;
  modalEl.appendChild(err);
  modalEl.appendChild(el("div", "set-hint", "超出上限时会自动删除最早的记录"));

  const c1 = chkRow("记录图片", "set-images", S.init.record_images);
  c1.row.classList.add("set-chk-first");
  modalEl.appendChild(c1.row);

  const c2 = chkRow("关闭窗口时隐藏到系统托盘", "set-tray", S.init.minimize_on_close);
  c2.row.classList.add("set-chk-gap");
  modalEl.appendChild(c2.row);
  modalEl.appendChild(
    el("div", "set-hint", "勾选后点 × 缩到右下角通知区域，程序继续在后台记录；")
  );
  modalEl.appendChild(el("div", "set-hint", "点托盘图标可重新打开窗口，右键托盘图标可退出。"));

  const c3 = chkRow("开机自动启动", "set-auto", auto);
  c3.row.classList.add("set-chk-gap");
  modalEl.appendChild(c3.row);
  modalEl.appendChild(el("div", "set-hint", "登录 Windows 后自动运行；已开启托盘时静默启动。"));

  const foot = el("div", "set-foot");
  const quit = el("button", "flat-btn danger", "退出程序");
  quit.type = "button";
  quit.addEventListener("click", () => {
    invoke("quit_app").catch(() => {});
  });
  const cancel = el("button", "flat-btn", "取消");
  cancel.type = "button";
  cancel.addEventListener("click", closeModal);
  const ok = el("button", "flat-btn primary", "保存");
  ok.type = "button";
  ok.addEventListener("click", saveSettings);
  const spacer = el("span", "set-spacer");
  foot.append(quit, spacer, cancel, ok);
  modalEl.appendChild(foot);

  setRefs.max = inp;
  setRefs.err = err;
  setRefs.images = c1.cb;
  setRefs.tray = c2.cb;
  setRefs.auto = c3.cb;

  modalMaskEl.hidden = false;
  modalEl.focus();
  inp.focus();
  inp.select();
}

async function saveSettings() {
  if (!S.modal || S.modal.type !== "settings" || S.modal.busy) return;
  const raw = String(setRefs.max ? setRefs.max.value : "").trim();
  const num = Number(raw);
  if (raw === "" || !isFinite(num)) {
    if (setRefs.err) setRefs.err.hidden = false;
    toast("请输入数字");
    if (setRefs.max) {
      setRefs.max.focus();
      setRefs.max.select();
    }
    return;
  }
  const v = Math.max(10, Math.min(5000, Math.trunc(num)));
  const payload = {
    maxItems: v,
    recordImages: !!setRefs.images.checked,
    minimizeOnClose: !!setRefs.tray.checked,
    autostart: !!setRefs.auto.checked,
  };
  S.modal.busy = true;
  let r;
  try {
    r = await invoke("save_settings", payload);
  } catch (e) {
    S.modal.busy = false;
    toast("保存失败");
    return;
  }
  S.modal.busy = false;
  if (S.init) {
    S.init.max_items = r.max_items;
    S.init.record_images = payload.recordImages;
    S.init.minimize_on_close = payload.minimizeOnClose;
  }
  closeModal();
  await reloadView({ resetScroll: true });
  if (!r.autostart_ok) toast("开机自启设置失败（可能被杀毒软件拦截）");
  else toast("设置已保存");
}

settingsBtn.addEventListener("click", () => {
  requestSettings();
});

/* ---------- 右键菜单 ---------- */
function closeCtx() {
  if (!ctxEl.hidden) {
    ctxEl.hidden = true;
    ctxEl.textContent = "";
  }
  S.ctxItem = null;
  S.ctxCard = null;
}

function ctxAdd(label, fn, danger) {
  const d = document.createElement("div");
  d.className = "ctx-item" + (danger ? " danger" : "");
  d.textContent = label;
  d.addEventListener("click", (e) => {
    e.stopPropagation();
    closeCtx();
    fn();
  });
  ctxEl.appendChild(d);
}

function openCtx(x, y, c, cardEl) {
  closeCtx();
  S.ctxItem = c;
  S.ctxCard = cardEl;
  const cardRef = cardEl;
  ctxAdd("复制", () => {
    copyCard(cardRef && cardRef.isConnected ? cardRef : null, c.id);
  });
  ctxAdd("删除", () => doDelete(c.id));
  const sep = document.createElement("div");
  sep.className = "ctx-sep";
  ctxEl.appendChild(sep);
  ctxAdd("清空全部", requestClear);
  ctxAdd("退出程序", () => {
    invoke("quit_app").catch(() => {});
  });
  ctxEl.hidden = false;
  const rect = ctxEl.getBoundingClientRect();
  const px = Math.max(4, Math.min(x, window.innerWidth - rect.width - 4));
  const py = Math.max(4, Math.min(y, window.innerHeight - rect.height - 4));
  ctxEl.style.left = px + "px";
  ctxEl.style.top = py + "px";
}

document.addEventListener("mousedown", (e) => {
  if (!ctxEl.hidden && !ctxEl.contains(e.target)) closeCtx();
});
document.addEventListener("contextmenu", (e) => {
  const t = e.target;
  if (t && t.closest && t.closest("input, textarea")) return;
  e.preventDefault();
  if (!ctxEl.contains(e.target)) closeCtx();
});
window.addEventListener("blur", closeCtx);

/* ---------- 键盘 ---------- */
document.addEventListener(
  "keydown",
  (e) => {
    if (e.key === "F5" || (e.ctrlKey && !e.altKey && !e.metaKey && e.key.toLowerCase() === "p")) {
      e.preventDefault();
      return;
    }
    if (S.modal) {
      if (e.key === "Escape") {
        e.preventDefault();
        if (!S.modal.busy) closeModal();
      } else if (e.key === "Enter") {
        e.preventDefault();
        if (S.modal.type === "clear") confirmClear();
        else if (S.modal.type === "settings") saveSettings();
      }
      return;
    }
    if (e.key === "Escape" && !ctxEl.hidden) {
      e.preventDefault();
      closeCtx();
    }
  },
  true
);

/* ---------- 尺寸变化：重新布局 ---------- */
function onResizeCheck() {
  if (!S.meta || !S.meta.gen) return;
  const cw = currentCw();
  if (cw !== S.cw) reloadView({ keepScroll: true });
}

if (window.ResizeObserver) {
  const ro = new ResizeObserver(() => {
    if (!S.ready) return;
    clearTimeout(S.resizeTimer);
    S.resizeTimer = setTimeout(onResizeCheck, 120);
  });
  ro.observe(wrapEl);
}
window.addEventListener("resize", () => {
  if (!S.ready) return;
  clearTimeout(S.resizeTimer);
  S.resizeTimer = setTimeout(onResizeCheck, 120);
});

/* ---------- 启动 ---------- */
async function boot() {
  try {
    S.charW = measureCharW();
    S.init = await invoke("app_init");
    setPinUi(S.init.always_top);

    await listen("items-changed", () => {
      if (!S.ready) return;
      closeCtx();
      reloadView({ keepScroll: true });
    });

    await reloadView({ resetScroll: true });
    S.ready = true;
    await invoke("ui_ready");
    scheduleBodyParseAfterPaint();
  } catch (e) {
    statusEl.classList.remove("accent");
    statusEl.textContent = "初始化失败：" + e;
  }
}

boot();
