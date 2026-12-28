#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""
剪切板记录器 —— 记录剪切/复制的文本与图片，点击即可再次复制。

特性:
  * 自动监听剪贴板，记录时间 + 内容(文本 / 图片)
  * 重复内容只保留一条(再次复制时移到最上方并更新时间)
  * 点击任意条目即可复制回剪贴板
  * 可设置最多保留条数(默认 500)
  * 数据本地持久化，重启不丢
"""

import ctypes
import hashlib
import io
import json
import os
import re
import sys
import time
import tkinter as tk
import tkinter.font as tkfont
from tkinter import ttk

try:
    from PIL import Image, ImageGrab, ImageTk
    HAS_PIL = True
except Exception:
    HAS_PIL = False

try:
    import pystray
    HAS_TRAY = True
except Exception:
    HAS_TRAY = False

APP_NAME = "剪切板记录器"
APP_VER = "1.1"

CF_UNICODETEXT = 13
CF_DIB = 8
GMEM_MOVEABLE = 0x0002

user32 = ctypes.windll.user32
kernel32 = ctypes.windll.kernel32

user32.GetClipboardSequenceNumber.restype = ctypes.c_uint
user32.OpenClipboard.argtypes = [ctypes.c_void_p]
user32.GetClipboardData.restype = ctypes.c_void_p
user32.GetClipboardData.argtypes = [ctypes.c_uint]
user32.SetClipboardData.restype = ctypes.c_void_p
user32.SetClipboardData.argtypes = [ctypes.c_uint, ctypes.c_void_p]
kernel32.GlobalAlloc.restype = ctypes.c_void_p
kernel32.GlobalAlloc.argtypes = [ctypes.c_uint, ctypes.c_size_t]
kernel32.GlobalLock.restype = ctypes.c_void_p
kernel32.GlobalLock.argtypes = [ctypes.c_void_p]
kernel32.GlobalUnlock.argtypes = [ctypes.c_void_p]
kernel32.GlobalFree.restype = ctypes.c_void_p
kernel32.GlobalFree.argtypes = [ctypes.c_void_p]

# ---------------- 配色 ----------------
C = {
    "bg":       "#f3f4f6",
    "card":     "#ffffff",
    "card_hov": "#eef4ff",
    "line":     "#e4e7ec",
    "text":     "#1f2329",
    "sub":      "#8b93a1",
    "accent":   "#2f6bff",
    "accent_d": "#1f52d0",
    "head":     "#ffffff",
    "btn":      "#f0f2f5",
    "btn_hov":  "#e2e6ec",
    "danger":   "#e5484d",
}

MAX_TEXT_STORE = 100_000  # 单条文本最多存储字符数


# ---------------- 剪贴板底层 ----------------
def clip_seq():
    try:
        return user32.GetClipboardSequenceNumber()
    except Exception:
        return 0


def _open_clip(retry=8, delay=0.02):
    for _ in range(retry):
        if user32.OpenClipboard(None):
            return True
        time.sleep(delay)
    return False


def read_clip_text():
    """读取剪贴板纯文本。返回 (text, locked)
    locked=True 表示剪贴板正被其他程序占用，本次读取不可信，稍后应重试。"""
    if not _open_clip():
        return None, True
    try:
        h = user32.GetClipboardData(CF_UNICODETEXT)
        if not h:
            return None, False
        p = kernel32.GlobalLock(h)
        if not p:
            return None, True
        try:
            return ctypes.wstring_at(p), False
        finally:
            kernel32.GlobalUnlock(h)
    except Exception:
        return None, True
    finally:
        user32.CloseClipboard()


def _alloc_global(data: bytes):
    h = kernel32.GlobalAlloc(GMEM_MOVEABLE, len(data))
    if not h:
        return None
    p = kernel32.GlobalLock(h)
    if not p:
        return None
    ctypes.memmove(p, data, len(data))
    kernel32.GlobalUnlock(h)
    return h


def utf16le_bytes(text: str) -> bytes:
    """手写 UTF-16LE 编码（带结尾 0x0000）。
    不用 text.encode("utf-16-le")：PyInstaller 打包后 encodings.utf_16_le 可能缺失，
    encode 会抛 ImportError，导致文本复制直接报错。"""
    out = bytearray()
    for ch in text:
        cp = ord(ch)
        if cp < 0x10000:
            if 0xD800 <= cp <= 0xDFFF:      # 孤立代理，换成 U+FFFD
                out += b"\xfd\xff"
            else:
                out += cp.to_bytes(2, "little")
        else:
            cp -= 0x10000
            out += (0xD800 + (cp >> 10)).to_bytes(2, "little")
            out += (0xDC00 + (cp & 0x3FF)).to_bytes(2, "little")
    out += b"\x00\x00"
    return bytes(out)


def set_clip_text(text: str):
    data = utf16le_bytes(text)
    for _ in range(2):
        if not _open_clip():
            continue
        try:
            user32.EmptyClipboard()
            h = _alloc_global(data)
            if not h:
                return False
            if user32.SetClipboardData(CF_UNICODETEXT, h):
                return True
            try:
                kernel32.GlobalFree(ctypes.c_void_p(h))
            except Exception:
                pass
        finally:
            user32.CloseClipboard()
        time.sleep(0.05)
    return False


def set_clip_image(path: str):
    """把图片文件写入剪贴板(CF_DIB)"""
    if not HAS_PIL:
        return False
    try:
        img = Image.open(path)
        img.load()
    except Exception:
        return False
    if img.mode in ("RGBA", "LA", "P"):
        img = img.convert("RGBA")
        bg = Image.new("RGB", img.size, (255, 255, 255))
        bg.paste(img, mask=img.split()[-1])
        img = bg
    elif img.mode != "RGB":
        img = img.convert("RGB")
    buf = io.BytesIO()
    img.save(buf, "BMP")
    data = buf.getvalue()[14:]  # 去掉 14 字节 BMP 文件头，得到 DIB
    for _ in range(2):
        if not _open_clip():
            continue
        try:
            user32.EmptyClipboard()
            h = _alloc_global(data)
            if not h:
                return False
            if user32.SetClipboardData(CF_DIB, h):
                return True
            try:
                kernel32.GlobalFree(ctypes.c_void_p(h))
            except Exception:
                pass
        finally:
            user32.CloseClipboard()
        time.sleep(0.05)
    return False


# ---------------- 工具 ----------------
def fmt_time(ts):
    t = time.localtime(ts)
    n = time.localtime()
    if (t.tm_year, t.tm_yday) == (n.tm_year, n.tm_yday):
        return time.strftime("%H:%M:%S", t)
    if t.tm_year == n.tm_year and t.tm_yday == n.tm_yday - 1:
        return "昨天 " + time.strftime("%H:%M", t)
    if t.tm_year == n.tm_year:
        return time.strftime("%m-%d %H:%M", t)
    return time.strftime("%Y-%m-%d %H:%M", t)


def human_size(n):
    if n < 1024:
        return "%d B" % n
    if n < 1024 * 1024:
        return "%.1f KB" % (n / 1024)
    return "%.1f MB" % (n / 1024 / 1024)


def resolve_data_dir():
    env = os.environ.get("CB_DATA_DIR")
    if env:
        try:
            os.makedirs(env, exist_ok=True)
            return env
        except Exception:
            pass
    if getattr(sys, "frozen", False):
        base = os.path.dirname(sys.executable)
    else:
        base = os.path.dirname(os.path.abspath(__file__))
    d = os.path.join(base, "data")
    try:
        os.makedirs(d, exist_ok=True)
        probe = os.path.join(d, ".probe")
        with open(probe, "w") as f:
            f.write("1")
        os.remove(probe)
        return d
    except Exception:
        d = os.path.join(os.environ.get("APPDATA", os.path.expanduser("~")), "ClipboardRecorder")
        os.makedirs(d, exist_ok=True)
        return d


# ---------------- 开机自启（HKCU\...\Run，无需管理员权限） ----------------
AUTOSTART_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"
AUTOSTART_NAME = "ClipboardRecorder"


def launch_command():
    """返回开机启动命令行。打包后是 exe --startup，源码模式是 python 脚本 --startup"""
    exe = sys.executable
    if getattr(sys, "frozen", False):
        return '"%s" --startup' % exe
    return '"%s" "%s" --startup' % (exe, os.path.abspath(__file__))


def get_autostart():
    try:
        import winreg
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, AUTOSTART_KEY) as k:
            winreg.QueryValueEx(k, AUTOSTART_NAME)
        return True
    except Exception:
        return False


def set_autostart(on):
    try:
        import winreg
        with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, AUTOSTART_KEY, 0,
                                winreg.KEY_SET_VALUE) as k:
            if on:
                winreg.SetValueEx(k, AUTOSTART_NAME, 0, winreg.REG_SZ, launch_command())
            else:
                try:
                    winreg.DeleteValue(k, AUTOSTART_NAME)
                except FileNotFoundError:
                    pass
        return True
    except Exception:
        return False


# ---------------- 主程序 ----------------
class App:
    def __init__(self, startup=False):
        self.startup = startup
        self.data_dir = resolve_data_dir()
        self.img_dir = os.path.join(self.data_dir, "images")
        os.makedirs(self.img_dir, exist_ok=True)
        self.store_path = os.path.join(self.data_dir, "store.json")

        self.items = []
        self.max_items = 500
        self.record_images = True
        self.always_top = False
        self.minimize_on_close = False
        self.search_kw = ""
        self._thumb_cache = {}
        self._draw_err = set()
        self._dirty = False
        self._save_job = None
        self._toast_job = None
        self._last_seq = -1
        self._retry = 0
        self._paused = False
        self._saved_geo = ""
        self._tray = None
        self._tray_action = None
        self._drawn = set()
        self._bgids = {}
        self._hover_idx = None
        self._empty_drawn = False
        self._lay = []
        self._vis = []
        self._cw = 0
        self._resize_job = None

        self._load()

        self.root = tk.Tk()
        self.root.title(APP_NAME)
        try:
            self.root.tk.call("tk", "scaling", self.root.winfo_fpixels("1i") / 72.0)
        except Exception:
            pass
        self.S = max(1.0, self.root.winfo_fpixels("1i") / 96.0)

        self._setup_style()
        self._build_ui()
        self._set_icon()

        self.root.protocol("WM_DELETE_WINDOW", self.on_close)
        self.root.after(200, self._poll)
        self.root.after(30, lambda: self._relayout(False))

        # 自测钩子（打包后不受影响）
        st = os.environ.get("CB_SELFTEST", "")
        if st == "settings":
            self.root.after(600, self.open_settings)
        elif st == "clear":
            self.root.after(600, self.clear_all)
        elif st.startswith("search:"):
            kw = st[7:]
            self.root.after(700, lambda: self.search_var.set(kw))

        # 开机自启 + 已开启托盘 → 静默启动，不弹窗
        if self.startup and self.minimize_on_close:
            self.root.after(250, self._silent_start)

    def _silent_start(self):
        self.root.withdraw()
        self.start_tray()
        if self._tray is None:
            self.root.deiconify()

    # ---------- 尺寸 ----------
    def px(self, v):
        return int(round(v * self.S))

    # ---------- 数据 ----------
    def _load(self):
        try:
            with open(self.store_path, "r", encoding="utf-8") as f:
                data = json.load(f)
            self.items = [it for it in data.get("items", []) if isinstance(it, dict)]
            self.max_items = max(10, min(5000, int(data.get("max_items", 500))))
            self.record_images = bool(data.get("record_images", True))
            self.always_top = bool(data.get("always_top", False))
            self.minimize_on_close = bool(data.get("minimize_on_close", False))
            self._saved_geo = str(data.get("geometry", "") or "")
        except Exception:
            self.items = []
        # 清理缺失图片的条目
        keep = []
        for it in self.items:
            if it.get("type") == "image":
                f = os.path.join(self.img_dir, it.get("file", ""))
                if not it.get("file") or not os.path.exists(f):
                    continue
            keep.append(it)
        self.items = keep
        if len(self.items) > self.max_items:
            for it in self.items[self.max_items:]:
                self._remove_files(it)
            del self.items[self.max_items:]

    def save(self, now=False):
        if self._save_job:
            try:
                self.root.after_cancel(self._save_job)
            except Exception:
                pass
            self._save_job = None
        if not now:
            self._save_job = self.root.after(700, lambda: self.save(True))
            return
        data = {
            "version": APP_VER,
            "max_items": self.max_items,
            "record_images": self.record_images,
            "always_top": self.always_top,
            "minimize_on_close": self.minimize_on_close,
            "geometry": self._saved_geo,
            "items": self.items,
        }
        tmp = self.store_path + ".tmp"
        try:
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump(data, f, ensure_ascii=False)
            os.replace(tmp, self.store_path)
        except Exception:
            pass

    # ---------- 样式 ----------
    def _setup_style(self):
        fam = "Microsoft YaHei UI"
        self.f_title = (fam, 11, "bold")
        self.f_body = (fam, 9)
        self.f_small = (fam, 8)
        self.f_btn = (fam, 9)
        self._fm = tkfont.Font(root=self.root, font=self.f_body)
        self._fs = tkfont.Font(root=self.root, font=self.f_small)
        self._line_h = self._fm.metrics("linespace")
        try:
            self._char_w = max(1, self._fm.measure("汉"))
        except Exception:
            self._char_w = self.px(12)
        self._head_h = self._fs.metrics("linespace") + self.px(1)
        self._thumb_h = self.px(62)
        style = ttk.Style(self.root)
        try:
            style.theme_use("clam")
        except Exception:
            pass
        style.configure("Slim.Vertical.TScrollbar", gripcount=0,
                        background="#cfd4dc", darkcolor="#f3f4f6", lightcolor="#f3f4f6",
                        troughcolor="#f3f4f6", bordercolor="#f3f4f6",
                        arrowcolor="#8b93a1", width=self.px(8))

    def _set_icon(self):
        for name in ("app.ico", "icon.ico"):
            base = getattr(sys, "_MEIPASS", os.path.dirname(os.path.abspath(__file__)))
            p = os.path.join(base, name)
            if os.path.exists(p):
                try:
                    self.root.iconbitmap(p)
                    return
                except Exception:
                    pass

    # ---------- 界面 ----------
    def _build_ui(self):
        r = self.root
        sw, sh = r.winfo_screenwidth(), r.winfo_screenheight()
        applied = False
        if self._saved_geo:
            m = re.match(r"^(\d+)x(\d+)([+-]\d+)([+-]\d+)$", self._saved_geo.strip())
            if m:
                gw, gh, gx, gy = (int(x) for x in m.groups())
                if 200 < gw <= sw and 200 < gh <= sh and -sw < gx < sw and -sh < gy < sh:
                    r.geometry("%dx%d+%d+%d" % (gw, gh, gx, gy))
                    applied = True
        if not applied:
            w = min(self.px(478), int(sw * 0.92))
            h = min(self.px(700), int(sh * 0.78))
            r.geometry("%dx%d+%d+%d" % (w, h, int((sw - w) / 2), int((sh - h) / 2.6)))
        r.minsize(self.px(340), self.px(380))
        r.configure(bg=C["bg"])

        # ===== 顶部：搜索框 + 置顶 =====
        head = tk.Frame(r, bg=C["head"])
        head.pack(fill="x")
        tk.Frame(r, bg=C["line"], height=1).pack(fill="x")

        row = tk.Frame(head, bg=C["head"])
        row.pack(fill="x", padx=self.px(12), pady=self.px(10))

        self.pin_btn = self._flat_btn(row, "置顶", self.toggle_pin)
        self.pin_btn.pack(side="right", padx=(self.px(8), 0))

        sbox = tk.Frame(row, bg=C["btn"], highlightthickness=1,
                        highlightbackground=C["line"])
        sbox.pack(side="left", fill="x", expand=True)
        self.search_var = tk.StringVar()
        self.search_var.trace_add("write", lambda *a: self.on_search())
        self.entry = tk.Entry(sbox, textvariable=self.search_var, font=self.f_body,
                              bg=C["btn"], fg=C["text"], relief="flat", bd=0,
                              insertbackground=C["text"], highlightthickness=0)
        self.entry.pack(side="left", fill="x", expand=True, ipady=self.px(5),
                        padx=(self.px(9), self.px(2)), pady=self.px(1))

        self.clear_s = tk.Label(sbox, text="×", font=(self.f_body[0], 11), bg=C["btn"], fg=C["sub"],
                                cursor="hand2")
        self.clear_s.bind("<Button-1>", lambda e: self.search_var.set(""))

        self.ph = tk.Label(sbox, text="搜索记录…", font=self.f_body, bg=C["btn"], fg=C["sub"])
        self.ph.place(x=self.px(10), rely=0.5, anchor="w")
        self.ph.bind("<Button-1>", lambda e: self.entry.focus_set())
        self.entry.bind("<FocusIn>", lambda e: self.ph.place_forget())
        self.entry.bind("<FocusOut>", lambda e: self._sync_ph())
        sbox.bind("<Button-1>", lambda e: self.entry.focus_set())

        # ===== 列表 =====
        body = tk.Frame(r, bg=C["bg"])
        body.pack(fill="both", expand=True)

        self.canvas = tk.Canvas(body, bg=C["bg"], highlightthickness=0, bd=0)
        self.vbar = ttk.Scrollbar(body, orient="vertical", command=self.canvas.yview,
                                  style="Slim.Vertical.TScrollbar")
        self.canvas.configure(yscrollcommand=self._on_scroll_cmd)
        self.vbar.pack(side="right", fill="y")
        self.canvas.pack(side="left", fill="both", expand=True)

        self.canvas.bind("<Configure>", self._on_canvas_conf)
        self.canvas.bind("<Motion>", self._on_motion)
        self.canvas.bind("<Leave>", self._on_leave_canvas)
        self.canvas.bind("<Button-1>", self._on_canvas_click)
        self.canvas.bind("<Button-3>", self._on_canvas_rclick)
        self.root.bind_all("<MouseWheel>", self._on_wheel, add="+")

        # ===== 底部状态栏 =====
        tk.Frame(r, bg=C["line"], height=1).pack(fill="x")
        foot = tk.Frame(r, bg=C["head"], height=self.px(42))
        foot.pack(fill="x")
        foot.pack_propagate(False)

        self.status = tk.Label(foot, text="", font=self.f_small, bg=C["head"], fg=C["sub"],
                               anchor="w")
        self.status.pack(side="left", padx=self.px(14))

        self.btn_clear = self._flat_btn(foot, "清空", self.clear_all, kind="danger")
        self.btn_clear.pack(side="right", padx=(self.px(6), self.px(12)), pady=self.px(8))
        self.btn_set = self._flat_btn(foot, "设置", self.open_settings)
        self.btn_set.pack(side="right", pady=self.px(8))

        if self.always_top:
            self.toggle_pin(silent=True)

    def _flat_btn(self, parent, text, cmd, kind="normal"):
        fg = C["danger"] if kind == "danger" else C["text"]
        lbl = tk.Label(parent, text=text, font=self.f_btn, bg=C["btn"], fg=fg,
                       padx=self.px(12), pady=self.px(5), cursor="hand2")
        lbl.bind("<Button-1>", lambda e: cmd())
        lbl.bind("<Enter>", lambda e: lbl.configure(bg=C["btn_hov"]))
        lbl.bind("<Leave>", lambda e: lbl.configure(bg=C["btn"]))
        return lbl

    def _on_canvas_conf(self, e):
        if abs(e.width - self._cw) > 1:
            self._cw = e.width
            if self._resize_job:
                try:
                    self.root.after_cancel(self._resize_job)
                except Exception:
                    pass
            self._resize_job = self.root.after(120, self._do_resize)

    def _do_resize(self):
        self._resize_job = None
        self._relayout(keep_scroll=True)

    def _on_scroll_cmd(self, a, b):
        self.vbar.set(a, b)
        self._render_view()

    def _on_wheel(self, e):
        try:
            if e.widget.winfo_toplevel() is not self.root:
                return
        except Exception:
            return
        self.canvas.yview_scroll(int(-e.delta / 120 * 3), "units")

    # ---------- 列表渲染：canvas 直绘 + 视口虚拟化 ----------
    def render(self, keep_scroll=True):
        self._relayout(keep_scroll)

    def _update_status(self, shown=None):
        total = len(self.items)
        if self.search_kw:
            txt = "匹配 %d 条 / 共 %d 条 · 上限 %d 条" % (shown or 0, total, self.max_items)
        else:
            txt = "共 %d 条 · 上限 %d 条" % (total, self.max_items)
        self.status.configure(text=txt)

    def _visible_items(self):
        kw = self.search_kw.lower()
        if not kw:
            return list(self.items)
        return [it for it in self.items
                if it.get("type") == "text" and kw in (it.get("text") or "").lower()]

    def _text_preview(self, it):
        txt = (it.get("text") or "").replace("\r\n", "\n").replace("\r", "\n")
        txt = txt.replace("\t", "    ")
        body = " ".join([ln.strip() for ln in txt.split("\n") if ln.strip()])
        cap = max(4.0, self._wrap_w / max(1.0, self._char_w))
        budget = int(cap * 2 * 0.94)
        if len(body) > budget:
            body = body[:max(1, budget - 1)] + "…"
        return body

    def _text_rows(self, body):
        if not body:
            return 1
        n = len(body)
        wide = sum(1 for ch in body if ord(ch) > 127)
        eff = (wide + (n - wide) * 0.56) * 1.02
        cap = max(1.0, self._wrap_w / max(1.0, self._char_w))
        return max(1, min(2, int(-(-eff // cap))))

    def _card_h(self, it):
        head = self.px(6) + self._head_h + self.px(5)
        if it.get("type") == "image":
            return head + self._thumb_h + self.px(9)
        return head + self._text_rows(self._text_preview(it)) * self._line_h + self.px(10)

    def _relayout(self, keep_scroll=True):
        w = max(self.px(240), self.canvas.winfo_width())
        self._cw = w
        self._card_w = w - 2 * self.px(10)
        self._wrap_w = max(self.px(120), self._card_w - 2 * self.px(12))
        self._vis = self._visible_items()

        lay = []
        y = self.px(8)
        for it in self._vis:
            h = self._card_h(it)
            lay.append((y, h))
            y += h + self.px(6)
        self._lay = lay
        self._total = max(y, self.canvas.winfo_height())

        pos = self.canvas.yview()[0] if keep_scroll else 0.0
        self.canvas.configure(scrollregion=(0, 0, w, self._total))
        self._clear_cards()
        self._update_status(len(self._vis))
        self.canvas.yview_moveto(pos if keep_scroll else 0.0)
        self._render_view()

    def _clear_cards(self):
        self.canvas.delete("card")
        self.canvas.delete("empty")
        self._empty_drawn = False
        self._drawn.clear()
        self._bgids.clear()
        self._hover_idx = None

    def _render_view(self):
        if not self._vis:
            if not self._empty_drawn:
                self._draw_empty()
            return
        if self._empty_drawn:
            self.canvas.delete("empty")
            self._empty_drawn = False
        ch = max(1, self.canvas.winfo_height())
        top = self.canvas.canvasy(0)
        lo, hi = top - ch * 0.4, top + ch * 1.5
        need = set()
        for i, (y, h) in enumerate(self._lay):
            if y + h >= lo and y <= hi:
                need.add(i)
        for i in self._drawn - need:
            self.canvas.delete("k%d" % i)
        for i in sorted(need - self._drawn):
            try:
                self._draw_card(i)
            except Exception:
                if i not in self._draw_err:
                    self._draw_err.add(i)
                    import traceback
                    self._click_log("draw ERROR i=%d %s" % (
                        i, traceback.format_exc().replace("\n", " | ")[:300]))
        self._drawn = need

    def _draw_empty(self):
        msg = "当前搜索无结果" if self.search_kw else "复制或剪切的文字、图片会自动出现在这里"
        w = self.canvas.winfo_width()
        if w <= 1:
            w = max(self._cw, self.px(320))
        self.canvas.create_text(w // 2, self.px(80), text=msg, font=self.f_body,
                                fill=C["sub"], anchor="n", tags="empty")
        self._empty_drawn = True

    def _draw_card(self, i):
        it = self._vis[i]
        y, h = self._lay[i]
        x0 = self.px(8)
        x1 = self._card_w + self.px(8)
        pad = self.px(10)
        tags = ("card", "k%d" % i)
        is_img = it.get("type") == "image"
        accent = "#0b8f6a" if is_img else C["accent"]

        bgid = self.canvas.create_rectangle(x0, y, x1, y + h, fill=C["card"],
                                            outline=C["line"], tags=tags)
        # 左侧类型色条
        self.canvas.create_rectangle(x0, y + self.px(9), x0 + self.px(3), y + h - self.px(9),
                                     fill=accent, outline="", tags=tags)
        # 类型徽标
        tag_text = "图片" if is_img else "文本"
        bw = self._fs.measure(tag_text) + self.px(10)
        self.canvas.create_rectangle(x0 + pad, y + self.px(6), x0 + pad + bw,
                                     y + self.px(6) + self._head_h,
                                     fill="#e8f7f2" if is_img else "#eaf0ff",
                                     outline="", tags=tags)
        self.canvas.create_text(x0 + pad + bw / 2, y + self.px(6) + self._head_h / 2,
                                text=tag_text, font=self.f_small, fill=accent, tags=tags)
        # 时间
        self.canvas.create_text(x0 + pad + bw + self.px(7), y + self.px(6) + self._head_h / 2,
                                text=fmt_time(it.get("ts", time.time())), font=self.f_small,
                                fill=C["sub"], anchor="w", tags=tags)
        # 右侧信息
        if is_img:
            right = "%s×%s" % (it.get("w", "?"), it.get("h", "?"))
        else:
            right = "%d 字符" % len(it.get("text") or "")
        self.canvas.create_text(x1 - pad, y + self.px(6) + self._head_h / 2, text=right,
                                font=self.f_small, fill=C["sub"], anchor="e", tags=tags)

        cy = y + self.px(6) + self._head_h + self.px(4)
        if is_img:
            photo, tw = self._thumb(it)
            if photo is not None:
                self.canvas.create_image(x0 + pad, cy, image=photo, anchor="nw", tags=tags)
                self.canvas._imgref = photo
                tx = x0 + pad + tw + self.px(10)
            else:
                tx = x0 + pad
            self.canvas.create_text(tx, cy + self.px(2),
                                    text="%s × %s" % (it.get("w", "?"), it.get("h", "?")),
                                    font=self.f_body, fill=C["text"], anchor="nw", tags=tags)
            try:
                sz = human_size(os.path.getsize(os.path.join(self.img_dir, it.get("file", ""))))
            except Exception:
                sz = ""
            if sz:
                self.canvas.create_text(tx, cy + self.px(2) + self._line_h + self.px(2),
                                        text=sz, font=self.f_small, fill=C["sub"],
                                        anchor="nw", tags=tags)
        else:
            self.canvas.create_text(x0 + pad, cy, text=self._text_preview(it),
                                    font=self.f_body, fill=C["text"], anchor="nw",
                                    width=self._wrap_w, tags=tags)
        self._bgids[i] = bgid

    def _hit_index(self, event=None):
        """命中检测。优先用事件坐标反查图元——不能用 Tk 的 "current" 标签，
        因为鼠标移动后事件队列还没处理时它仍是上一张卡片，会导致点 A 复制成 B。"""
        def idx_of(cid):
            try:
                for t in self.canvas.gettags(cid):
                    if t.startswith("k"):
                        try:
                            return int(t[1:])
                        except Exception:
                            return None
            except Exception:
                pass
            return None

        if event is not None:
            try:
                cx = self.canvas.canvasx(event.x)
                cy = self.canvas.canvasy(event.y)
                for cid in reversed(self.canvas.find_overlapping(cx, cy, cx, cy)):
                    i = idx_of(cid)
                    if i is not None:
                        return i
                i = self._index_at_y(cy)   # 点在卡片之间的缝隙里
                if i is not None:
                    return i
            except Exception:
                pass

        try:
            for cid in self.canvas.find_withtag("current"):
                i = idx_of(cid)
                if i is not None:
                    return i
        except Exception:
            pass
        return None

    def _index_at_y(self, cy):
        """按 y 找卡片：完全命中直接返回，否则取最近的一张（缝隙里偏向更近的）"""
        best, best_d = None, None
        lim = self.px(8)
        for i, (y, h) in enumerate(self._lay):
            if y <= cy <= y + h:
                return i
            d = min(abs(cy - y), abs(cy - (y + h)))
            if d <= lim and (best_d is None or d < best_d):
                best, best_d = i, d
        return best

    def _set_hover(self, idx):
        if idx == self._hover_idx:
            return
        if self._hover_idx is not None:
            bg = self._bgids.get(self._hover_idx)
            if bg:
                try:
                    self.canvas.itemconfigure(bg, fill=C["card"])
                except Exception:
                    pass
        self._hover_idx = idx
        if idx is not None:
            bg = self._bgids.get(idx)
            if bg:
                try:
                    self.canvas.itemconfigure(bg, fill=C["card_hov"])
                except Exception:
                    pass

    def _on_motion(self, e):
        self._set_hover(self._hit_index(e))

    def _on_leave_canvas(self, _=None):
        self._set_hover(None)

    def _on_canvas_click(self, e):
        try:
            idx = self._hit_index(e)
        except Exception:
            idx = None
        if idx is None or idx >= len(self._vis):
            self._click_log("click miss x=%s y=%s lay=%d drawn=%d" % (
                getattr(e, "x", "?"), getattr(e, "y", "?"), len(self._lay), len(self._drawn)))
            self.toast("没有点到条目")
            return
        self.on_copy(self._vis[idx])

    def _on_canvas_rclick(self, e):
        idx = self._hit_index(e)
        if idx is None or idx >= len(self._vis):
            return
        self.on_context(e, self._vis[idx])

    def _thumb(self, it):
        key = it.get("id")
        cached = self._thumb_cache.get(key)
        if cached is not None:
            return cached
        name = it.get("thumb") or it.get("file")
        if not name:
            return None, 0
        p = os.path.join(self.img_dir, name)
        if not os.path.exists(p):
            return None, 0
        try:
            img = Image.open(p)
            img.load()
            r = self._thumb_h / max(1, img.height)
            nw = max(1, int(img.width * r))
            img = img.resize((nw, self._thumb_h), Image.LANCZOS)
            photo = ImageTk.PhotoImage(img)
            self._thumb_cache[key] = (photo, nw)
            return photo, nw
        except Exception:
            if key not in self._draw_err:
                self._draw_err.add(key)
                import traceback
                self._click_log("thumb ERROR id=%s %s" % (
                    (key or "")[:10], traceback.format_exc().replace("\n", " | ")[:300]))
            return None, 0

    # ---------- 监听 ----------
    def _poll(self):
        act = self._tray_action
        if act:
            self._tray_action = None
            if act == "show":
                self.show_window()
            elif act == "quit":
                self.quit_app()
                return
        try:
            seq = clip_seq()
            if seq != self._last_seq:
                if self.capture():
                    self._last_seq = seq
                    self._retry = 0
                else:
                    self._retry += 1
                    if self._retry >= 6:
                        self._last_seq = seq
                        self._retry = 0
        except Exception:
            pass
        self.root.after(260, self._poll)

    def capture(self):
        """捕获一次剪贴板。返回 False 表示剪贴板被占用，需要重试。"""
        text, locked = read_clip_text()
        if locked:
            return False
        if text is not None and text.strip():
            self.add_text(text)
            return True
        if not (HAS_PIL and self.record_images):
            return True
        try:
            data = ImageGrab.grabclipboard()
        except Exception:
            return False
        if isinstance(data, list):
            files = [str(p) for p in data if p]
            if files:
                self.add_text("\n".join(files))
        elif data is not None and hasattr(data, "size"):
            self.add_image(data)
        return True

    def _dedup(self, item_id):
        """已存在则移到最前并更新时间，返回是否命中"""
        for i, it in enumerate(self.items):
            if it.get("id") == item_id:
                it["ts"] = time.time()
                if i > 0:
                    self.items.insert(0, self.items.pop(i))
                return True
        return False

    def add_text(self, text):
        text = text[:MAX_TEXT_STORE]
        hid = hashlib.sha1(text.encode("utf-8", "ignore")).hexdigest()
        if self._dedup(hid):
            self.after_change(rebuild=True)
            return
        self.items.insert(0, {
            "id": hid, "type": "text", "text": text, "ts": time.time(),
        })
        self.trim()
        self.after_change(rebuild=True)

    def add_image(self, img):
        try:
            buf = io.BytesIO()
            img.save(buf, "PNG")
            raw = buf.getvalue()
        except Exception:
            return
        hid = hashlib.sha1(raw).hexdigest()[:20]
        if self._dedup(hid):
            self.after_change(rebuild=True)
            return
        fname = "%s.png" % hid
        fpath = os.path.join(self.img_dir, fname)
        if not os.path.exists(fpath):
            try:
                with open(fpath, "wb") as f:
                    f.write(raw)
            except Exception:
                return
        # 缩略图
        tname = "%s_t.png" % hid
        tpath = os.path.join(self.img_dir, tname)
        if not os.path.exists(tpath):
            try:
                t = img.copy()
                t.thumbnail((self.px(96), self.px(96)))
                t.save(tpath, "PNG")
            except Exception:
                tname = fname
        if hid in self._thumb_cache:
            del self._thumb_cache[hid]
        self.items.insert(0, {
            "id": hid, "type": "image", "file": fname, "thumb": tname,
            "w": img.size[0], "h": img.size[1], "ts": time.time(),
        })
        self.trim()
        self.after_change(rebuild=True)

    def trim(self):
        overflow = self.items[self.max_items:]
        if not overflow:
            return
        del self.items[self.max_items:]
        for it in overflow:
            self._remove_files(it)

    def _remove_files(self, it):
        if it.get("type") != "image":
            return
        for k in ("file", "thumb"):
            n = it.get(k)
            if not n:
                continue
            p = os.path.join(self.img_dir, n)
            try:
                if os.path.exists(p):
                    os.remove(p)
            except Exception:
                pass
        self._thumb_cache.pop(it.get("id"), None)

    def after_change(self, rebuild=True):
        self.save()
        if rebuild:
            self.render(keep_scroll=True)

    # ---------- 交互 ----------
    def on_search(self):
        kw = self.search_var.get().strip()
        self.search_kw = kw
        if kw:
            self.clear_s.pack(side="right", padx=self.px(7))
        else:
            self.clear_s.pack_forget()
        self._sync_ph()
        self.render(keep_scroll=False)

    def _sync_ph(self):
        if self.search_var.get() or self.entry.focus_get() is self.entry:
            self.ph.place_forget()
        else:
            self.ph.place(x=self.px(10), rely=0.5, anchor="w")

    def on_copy(self, it):
        try:
            ok = False
            for _ in range(2):
                if it.get("type") == "image":
                    ok = set_clip_image(os.path.join(self.img_dir, it.get("file", "")))
                else:
                    ok = set_clip_text(it.get("text") or "")
                if ok:
                    break
                time.sleep(0.06)
            self.root.update_idletasks()
            time.sleep(0.03)
            self._last_seq = clip_seq()
            # 文本：读回校验，确保剪贴板里真的是这条
            verify = ""
            if it.get("type") == "text":
                t, locked = read_clip_text()
                if not locked:
                    want = it.get("text") or ""
                    if t == want:
                        verify = "equal"
                    else:
                        verify = "diff:%r" % (t or "")[:30]
                        ok = False
            # 列表保持原样（不改时间、不挪位置、不滚到顶部），只做一次高亮反馈
            idx = None
            for i, x in enumerate(self._vis):
                if x.get("id") == it.get("id"):
                    idx = i
                    break
            self._click_log("copy id=%s type=%s ok=%s verify=%s idx=%s" % (
                (it.get("id") or "")[:10], it.get("type"), ok, verify, idx))
            if ok and idx is not None:
                self._flash(idx)
            self.toast("已复制" if ok else "复制失败")
        except Exception:
            import traceback
            self._click_log("copy ERROR " + traceback.format_exc().replace("\n", " | ")[:500])
            self.toast("复制出错")

    def _click_log(self, line):
        try:
            p = os.path.join(self.data_dir, "click.log")
            try:
                if os.path.getsize(p) > 200 * 1024:
                    with open(p, "r", encoding="utf-8", errors="ignore") as f:
                        tail = f.readlines()[-300:]
                    with open(p, "w", encoding="utf-8") as f:
                        f.writelines(tail)
            except OSError:
                pass
            with open(p, "a", encoding="utf-8") as f:
                f.write("%s  %s\n" % (time.strftime("%m-%d %H:%M:%S"), line))
        except Exception:
            pass

    def _flash(self, idx):
        bg = self._bgids.get(idx)
        if not bg:
            return
        try:
            self.canvas.itemconfigure(bg, fill="#dce7ff", outline=C["accent"])
        except Exception:
            return

        def restore():
            try:
                if self._bgids.get(idx) == bg:
                    self.canvas.itemconfigure(
                        bg, fill=C["card_hov"] if self._hover_idx == idx else C["card"],
                        outline=C["line"])
            except Exception:
                pass

        self.root.after(700, restore)

    def on_context(self, event, it):
        m = tk.Menu(self.root, tearoff=0, font=self.f_body)
        m.add_command(label="复制", command=lambda: self.on_copy(it))
        m.add_command(label="删除", command=lambda: self.delete_item(it))
        m.add_separator()
        m.add_command(label="清空全部", command=self.clear_all)
        m.add_command(label="退出程序", command=self.quit_app)
        try:
            m.tk_popup(event.x_root, event.y_root)
        finally:
            m.grab_release()

    def delete_item(self, it):
        for i, x in enumerate(self.items):
            if x.get("id") == it.get("id"):
                self.items.pop(i)
                self._remove_files(x)
                break
        self.after_change(rebuild=True)
        self.toast("已删除")

    def clear_all(self):
        if not self.items:
            self.toast("没有记录")
            return
        win = self._toplevel("确认清空")
        win.resizable(False, False)
        win.transient(self.root)
        self._center_on(win, self.px(300), self.px(140))
        tk.Label(win, text="确定清空全部 %d 条记录？" % len(self.items), font=self.f_body,
                 bg=C["head"], fg=C["text"]).pack(pady=(self.px(26), self.px(16)))
        row = tk.Frame(win, bg=C["head"])
        row.pack()
        b1 = self._flat_btn(row, "取消", win.destroy)
        b1.pack(side="left", padx=self.px(6))
        b2 = self._flat_btn(row, "清空", lambda: (self._do_clear(), win.destroy()), kind="danger")
        b2.pack(side="left", padx=self.px(6))
        win.grab_set()

    def _do_clear(self):
        for it in self.items:
            self._remove_files(it)
        self.items = []
        self.save(True)
        self.render(keep_scroll=False)
        self.toast("已清空")

    def _toplevel(self, title):
        win = tk.Toplevel(self.root)
        win.title(title)
        win.configure(bg=C["head"])
        p = self._icon_path()
        if p:
            try:
                win.iconbitmap(p)
            except Exception:
                pass
        return win

    def open_settings(self):
        win = self._toplevel("设置")
        win.resizable(False, False)
        win.transient(self.root)
        self._center_on(win, self.px(360), self.px(330))

        pad = self.px(20)
        tk.Label(win, text="最多保留条数", font=self.f_body, bg=C["head"],
                 fg=C["text"]).pack(anchor="w", padx=pad, pady=(pad, self.px(6)))

        row = tk.Frame(win, bg=C["head"])
        row.pack(anchor="w", padx=pad)
        var = tk.StringVar(value=str(self.max_items))
        sp = tk.Spinbox(row, from_=10, to=5000, increment=50, textvariable=var,
                        font=self.f_body, width=8, relief="flat", bd=0,
                        bg=C["btn"], fg=C["text"], buttonbackground=C["btn"],
                        highlightthickness=1, highlightbackground=C["line"],
                        justify="center")
        sp.pack(side="left", ipady=self.px(4), ipadx=self.px(4))
        tk.Label(row, text="条  (10 - 5000)", font=self.f_small, bg=C["head"],
                 fg=C["sub"]).pack(side="left", padx=(self.px(8), 0))

        tk.Label(win, text="超出上限时会自动删除最早的记录", font=self.f_small,
                 bg=C["head"], fg=C["sub"]).pack(anchor="w", padx=pad, pady=(self.px(7), 0))

        iv = tk.BooleanVar(value=self.record_images)
        mk = self._check_row(win, "记录图片", iv, pad)

        mv = tk.BooleanVar(value=self.minimize_on_close)
        self._check_row(win, "关闭窗口时隐藏到系统托盘", mv, None, pady=(self.px(14), 0))
        tk.Label(win, text="勾选后点 × 缩到右下角通知区域，程序继续在后台记录；", font=self.f_small,
                 bg=C["head"], fg=C["sub"]).pack(anchor="w", padx=pad, pady=(self.px(2), 0))
        tk.Label(win, text="点托盘图标可重新打开窗口，右键托盘图标可退出。", font=self.f_small,
                 bg=C["head"], fg=C["sub"]).pack(anchor="w", padx=pad)

        av = tk.BooleanVar(value=get_autostart())
        self._check_row(win, "开机自动启动", av, None, pady=(self.px(14), 0))
        tk.Label(win, text="登录 Windows 后自动运行；已开启托盘时静默启动。", font=self.f_small,
                 bg=C["head"], fg=C["sub"]).pack(anchor="w", padx=pad, pady=(self.px(2), 0))

        def do_save():
            try:
                v = int(float(var.get()))
            except Exception:
                self.toast("请输入数字")
                return
            v = max(10, min(5000, v))
            self.max_items = v
            self.record_images = bool(iv.get())
            self.minimize_on_close = bool(mv.get())
            if not self.minimize_on_close:
                self.stop_tray()
            want_auto = bool(av.get())
            if want_auto != get_autostart():
                if not set_autostart(want_auto):
                    self.toast("开机自启设置失败（可能被杀毒软件拦截）")
            self.trim()
            self.save(True)
            self.render(keep_scroll=False)
            self.toast("设置已保存")
            win.destroy()

        brow = tk.Frame(win, bg=C["head"])
        brow.pack(side="bottom", fill="x", padx=pad, pady=pad)
        b2 = self._flat_btn(brow, "保存", do_save)
        b2.pack(side="right")
        b1 = self._flat_btn(brow, "取消", win.destroy)
        b1.pack(side="right", padx=(0, self.px(8)))
        bq = self._flat_btn(brow, "退出程序", self.quit_app, kind="danger")
        bq.pack(side="left")
        win.bind("<Return>", lambda e: do_save())
        win.grab_set()

    def _check_row(self, parent, text, var, pad=None, pady=None):
        cb = tk.Checkbutton(parent, text=text, variable=var, font=self.f_body,
                            bg=C["head"], fg=C["text"], activebackground=C["head"],
                            activeforeground=C["text"], selectcolor=C["head"],
                            anchor="w", highlightthickness=0, bd=0, cursor="hand2")
        if pad is None:
            cb.pack(anchor="w", padx=self.px(16), pady=pady or 0)
        else:
            cb.pack(anchor="w", padx=pad - self.px(4), pady=(self.px(16), 0))
        return cb

    def _center_on(self, win, w, h):
        win.update_idletasks()
        x = self.root.winfo_rootx() + (self.root.winfo_width() - w) // 2
        y = self.root.winfo_rooty() + (self.root.winfo_height() - h) // 3
        win.geometry("%dx%d+%d+%d" % (w, h, max(0, x), max(0, y)))

    def toggle_pin(self, silent=False):
        self.always_top = not self.always_top
        self.root.attributes("-topmost", self.always_top)
        self.pin_btn.configure(fg=C["accent"] if self.always_top else C["text"],
                               text="已置顶" if self.always_top else "置顶")
        if not silent:
            self.save(True)

    def toast(self, msg):
        if self._toast_job:
            try:
                self.root.after_cancel(self._toast_job)
            except Exception:
                pass
        self.status.configure(text=msg, fg=C["accent"])
        self._toast_job = self.root.after(1400, self._end_toast)

    def _end_toast(self):
        self.status.configure(fg=C["sub"])
        self._update_status()
        self._toast_job = None

    def _snapshot_geo(self):
        try:
            if self.root.state() == "normal":
                geo = self.root.geometry()
                if not geo.startswith("1x1"):
                    self._saved_geo = geo
        except Exception:
            pass

    # ---------- 系统托盘 ----------
    def _icon_path(self):
        for base in (getattr(sys, "_MEIPASS", "") or "",
                     os.path.dirname(os.path.abspath(__file__))):
            p = os.path.join(base, "app.ico")
            if base and os.path.exists(p):
                return p
        return None

    def _tray_image(self):
        p = self._icon_path()
        if not p or not HAS_PIL:
            return None
        try:
            img = Image.open(p)
            try:
                sizes = img.ico.sizes()
                if sizes:
                    img.size = max(sizes)
                    img.load()
            except Exception:
                pass
            img = img.convert("RGBA")
            if max(img.size) > 64:
                img = img.resize((64, 64), Image.LANCZOS)
            return img
        except Exception:
            return None

    def start_tray(self):
        if self._tray is not None or not HAS_TRAY:
            return
        img = self._tray_image()
        if img is None:
            return
        menu = pystray.Menu(
            pystray.MenuItem("打开主窗口", self._tray_show, default=True),
            pystray.MenuItem("退出程序", self._tray_quit),
        )
        try:
            self._tray = pystray.Icon("clipboard_recorder", img, APP_NAME, menu)
            self._tray.run_detached()
        except Exception:
            self._tray = None

    def stop_tray(self):
        if self._tray is not None:
            try:
                self._tray.stop()
            except Exception:
                pass
            self._tray = None

    def _tray_show(self, *_):
        self._tray_action = "show"

    def _tray_quit(self, *_):
        self._tray_action = "quit"

    def hide_to_tray(self):
        first = self._tray is None
        self.start_tray()
        if self._tray is None:
            self.root.iconify()
            return
        self.root.withdraw()
        if first:
            try:
                self.root.after(1200, self._notify_tray)
            except Exception:
                pass

    def _notify_tray(self):
        if self._tray is None:
            return
        try:
            self._tray.notify("已缩到右下角通知区域，点图标可重新打开（若没看到请点任务栏的 ^）",
                              APP_NAME)
        except Exception:
            pass

    def show_window(self):
        try:
            self.root.deiconify()
            self.root.state("normal")
            self.root.lift()
            self.root.focus_force()
            self.root.attributes("-topmost", True)
            self.root.after(150, lambda: self.root.attributes("-topmost", self.always_top))
        except Exception:
            pass

    def on_close(self):
        self._snapshot_geo()
        self.save(True)
        if self.minimize_on_close:
            self.hide_to_tray()
            return
        self.quit_app()

    def quit_app(self):
        self._snapshot_geo()
        self.save(True)
        self.stop_tray()
        self.root.destroy()

    def run(self):
        self.root.mainloop()


_mutex_handle = None


def enable_dpi_aware():
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(1)
    except Exception:
        try:
            ctypes.windll.user32.SetProcessDPIAware()
        except Exception:
            pass


def single_instance():
    """已有实例则把它叫到前台并返回 False"""
    global _mutex_handle
    try:
        k32 = ctypes.WinDLL("kernel32", use_last_error=True)
        k32.CreateMutexW.restype = ctypes.c_void_p
        k32.CreateMutexW.argtypes = [ctypes.c_void_p, ctypes.c_bool, ctypes.c_wchar_p]
        _mutex_handle = k32.CreateMutexW(None, False, "Local\\ClipRecorderMutex_1_0")
        if ctypes.get_last_error() == 183:  # ERROR_ALREADY_EXISTS
            try:
                hwnd = user32.FindWindowW(None, APP_NAME)
                if hwnd:
                    user32.ShowWindow(hwnd, 9)
                    user32.SetForegroundWindow(hwnd)
            except Exception:
                pass
            return False
    except Exception:
        pass
    return True


def main():
    enable_dpi_aware()
    if not single_instance():
        return
    try:
        App(startup=("--startup" in sys.argv[1:])).run()
    except Exception:
        import traceback
        tb = traceback.format_exc()
        try:
            with open(os.path.join(resolve_data_dir(), "error.log"), "a", encoding="utf-8") as f:
                f.write(time.strftime("[%Y-%m-%d %H:%M:%S]\n") + tb + "\n")
        except Exception:
            pass
        try:
            user32.MessageBoxW(None, ("程序出现异常：\n\n" + tb[-700:] +
                                      "\n\n详细信息已写入 data\\error.log"), APP_NAME, 0x10)
        except Exception:
            pass


if __name__ == "__main__":
    main()
