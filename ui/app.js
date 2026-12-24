"use strict";

const T = window.__TAURI__;
const invoke = T ? T.core.invoke : mockInvoke;
const MOCK_L = {};
const listen = T ? T.event.listen : async (name, f) => { (MOCK_L[name] ||= []).push(f); return () => {}; };
const $ = (s) => document.querySelector(s);
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

const ICON = {
  play: '<svg class="i" viewBox="0 0 24 24"><path d="M8 5v14l11-7z"/></svg>',
  stop: '<svg class="i" viewBox="0 0 24 24"><rect x="7" y="7" width="10" height="10" rx="1.5"/></svg>',
  edit: '<svg class="i" viewBox="0 0 24 24"><path d="M4 20h4L19 9l-4-4L4 16zM13 7l4 4"/></svg>',
  grip: '<svg class="i" viewBox="0 0 24 24"><path d="M9 6v.01M9 12v.01M9 18v.01M15 6v.01M15 12v.01M15 18v.01"/></svg>',
  repeat: '<svg class="i" viewBox="0 0 24 24"><path d="M17 2l4 4-4 4M3 11V9a3 3 0 0 1 3-3h15M7 22l-4-4 4-4M21 13v2a3 3 0 0 1-3 3H3"/></svg>',
  hold: '<svg class="i" viewBox="0 0 24 24"><path d="M12 3v10M8 9l4 4 4-4M5 20h14"/></svg>',
  trim: '<svg class="i" viewBox="0 0 24 24"><circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M20 4L8.5 15.5M20 20L8.5 8.5"/></svg>',
  del: '<svg class="i" viewBox="0 0 24 24"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/></svg>',
};

const plural = (n, a, b, c) => { const m = n % 100, k = n % 10; return m > 10 && m < 20 ? c : k === 1 ? a : k > 1 && k < 5 ? b : c; };
const word = (n, a, b, c, en) => L(plural(n, a, b, c), en + (n === 1 ? "" : "s"));

function toast(text) {
  const el = $("#toast");
  el.textContent = text;
  el.classList.remove("hidden");
  clearTimeout(toast.t);
  toast.t = setTimeout(() => el.classList.add("hidden"), 2800);
}

/** Модалка. С `value` показывает поле ввода и возвращает введённый текст (или null). */
function ask(title, text, ok = "Да", danger = false, cancel = "Отмена", value = null) {
  return new Promise((resolve) => {
    $("#mTitle").textContent = title;
    $("#mText").textContent = text;
    $("#mText").classList.toggle("hidden", !text);
    $("#mOk").textContent = ok;
    $("#mCancel").textContent = cancel || "";
    $("#mCancel").classList.toggle("hidden", cancel === null);
    $("#mOk").className = "btn " + (danger ? "danger" : "primary");
    const inp = $("#mInput");
    inp.classList.toggle("hidden", value === null);
    if (value !== null) inp.value = value;
    $("#modal").classList.remove("hidden");
    if (value !== null) setTimeout(() => { inp.focus(); inp.select(); }, 30);
    const done = (v) => { $("#modal").classList.add("hidden"); resolve(v); };
    $("#mOk").onclick = () => done(value === null ? true : inp.value);
    $("#mCancel").onclick = () => done(value === null ? false : null);
    inp.onkeydown = (e) => { if (e.key === "Enter") $("#mOk").click(); if (e.key === "Escape") $("#mCancel").click(); };
  });
}

const info = (title, text) => ask(title, text, L("Понятно", "Got it"), false, null);

/* ---------- Окно и навигация ---------- */
if (T) {
  const w = T.window.getCurrentWindow();
  $("#btnMin").onclick = () => w.minimize();
  // Дожидаемся записи настроек, но не дольше секунды: окно должно закрыться в любом случае.
  $("#btnClose").onclick = async () => {
    await Promise.race([flushSave(), new Promise((r) => setTimeout(r, 1000))]);
    w.close();
  };
  T.app.getVersion().then((v) => ($("#ver").textContent = $("#aboutVer").textContent = "v" + v));
}

document.querySelectorAll(".sidebar a").forEach((a) => (a.onclick = () => show(a.dataset.page)));
document.querySelectorAll("[data-goto]").forEach((b) => (b.onclick = () => show(b.dataset.goto)));
function show(page) {
  document.querySelectorAll(".sidebar a").forEach((a) => a.classList.toggle("active", a.dataset.page === page));
  document.querySelectorAll(".page").forEach((p) => p.classList.toggle("active", p.id === "page-" + page));
  if (page === "mic") { loadDevices(); pollLevel(); }
}

(function waves() {
  let d = "";
  for (let i = 0; i < 28; i++) {
    const o = i * 5.5;
    d += `<path d="M-20 ${200 + o * 0.4} C 110 ${120 + o}, 230 ${300 - o * 0.6}, 540 ${90 + o * 1.1}" stroke-opacity="${(0.05 + i * 0.006).toFixed(3)}"/>`;
  }
  document.querySelectorAll(".waves").forEach((w) => (w.innerHTML = d));
})();

/* ---------- Горячие клавиши: запись сочетания ---------- */
const MODS = ["Control", "Alt", "Shift", "Meta", "AltGraph", "OS"];
// Без Ctrl/Alt/Shift можно только клавиши, которыми не печатают.
const SOLO = /^(F\d{1,2}|Numpad.+|Pause|Insert|Home|End|PageUp|PageDown|ScrollLock)$/;

function keyLabel(k) {
  if (!k) return "";
  return k.split("+").map((p) => p
    .replace(/^Key(.)$/, "$1").replace(/^Digit(.)$/, "$1")
    .replace(/^Numpad(\d)$/, "Num $1").replace(/^Numpad(.+)$/, "Num $1")
    .replace(/^Backspace$/, "Backspace").replace(/^Ctrl$/, "Ctrl")).join(" + ");
}

let recording = null; // { done(hotkey|null|"") }
/** Ждёт нажатия. Возвращает строку сочетания, "" — стереть, null — отмена. */
async function recordKey(btn) {
  if (recording) recording.done(null);
  await invoke("hotkeys_pause").catch(() => {});
  // Пока снимали клавиши, окно могло потерять фокус — тогда нажатия сюда уже не придут.
  if (!document.hasFocus()) return null;
  btn.classList.add("rec");
  btn.textContent = L("Нажмите сочетание…", "Press keys…");
  return new Promise((resolve) => {
    const onKey = (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (MODS.includes(e.key)) return;
      const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift"].filter(Boolean);
      if (!mods.length && e.code === "Escape") return finish(null);
      if (!mods.length && (e.code === "Backspace" || e.code === "Delete")) return finish("");
      if (!e.code) return;
      if (!mods.length && !SOLO.test(e.code)) {
        btn.textContent = L("Добавьте Ctrl, Alt или Shift", "Add Ctrl, Alt or Shift");
        return;
      }
      finish([...mods, e.code].join("+"));
    };
    const onBlur = () => finish(null);
    // Забыли про запись — клавиши не должны молчать вечно.
    const timer = setTimeout(() => finish(null), 20000);
    function finish(v) {
      clearTimeout(timer);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("blur", onBlur);
      document.removeEventListener("mousedown", onDown, true);
      btn.classList.remove("rec");
      recording = null;
      resolve(v);
    }
    const onDown = (e) => { if (e.target !== btn) finish(null); };
    recording = { done: finish };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("blur", onBlur);
    document.addEventListener("mousedown", onDown, true);
  });
}

function paintKey(btn, k, bad) {
  btn.textContent = k ? keyLabel(k) : L("Задать клавишу", "Set hotkey");
  btn.classList.toggle("set", !!k);
  btn.classList.toggle("bad", !!bad);
  btn.title = bad ? L("Сочетание занято другой программой — выберите другое", "Taken by another program — pick another") : L("Нажмите, чтобы задать. Backspace — убрать.", "Click to set. Backspace clears.");
}

/* ---------- Звуки ---------- */
let sounds = [];
let folders = [];
let failed = [];
let folder = 0; // открытая папка, 0 — все звуки
try { folder = Number(localStorage.getItem("folder")) || 0; } catch {}
let playingIds = new Set();
let status = { cable: false, out: "", mic: "", voice_live: false, error: "" };

async function loadLibrary() {
  const r = await invoke("get_library");
  sounds = r.sounds;
  folders = r.folders;
  failed = r.failed;
  if (!folders.some((f) => f.id === folder)) folder = 0;
  renderSounds();
}

const norm = (s) => s.toLowerCase().replace(/ё/g, "е");
/** Ищем по всей библиотеке, в какой бы папке мы ни были. */
function visibleSounds() {
  const words = norm($("#search").value).split(/\s+/).filter(Boolean);
  if (words.length) return sounds.filter((s) => words.every((w) => norm(s.name).includes(w)));
  return folder ? sounds.filter((s) => s.folder === folder) : sounds;
}

function renderFolders() {
  const searching = !!$("#search").value.trim();
  const chip = (id, name, n) => `<button class="chip ${id === folder && !searching ? "active" : ""}" data-folder="${id}" data-raw><span>${esc(name)}</span><b>${n}</b></button>`;
  $("#folders").innerHTML = chip(0, L("Все", "All"), sounds.length)
    + folders.map((f) => chip(f.id, f.name, sounds.filter((s) => s.folder === f.id).length)).join("")
    + '<button class="chip off" data-new>+ Папка</button>'
    + (folder && !searching ? `<button class="icon-btn" data-rename title="Переименовать папку">${ICON.edit}</button><button class="icon-btn del" data-remove title="Удалить папку">${ICON.del}</button>` : "");
}

function tagsOf(s) {
  const f = folders.find((x) => x.id === s.folder);
  return (s.repeat ? `<span title="Повторять по кругу">${ICON.repeat}</span>` : "")
    + (s.hold ? `<span title="Играет, пока держите клавишу">${ICON.hold}</span>` : "")
    + (s.start_ms || s.end_ms ? `<span title="Обрезка">${ICON.trim}</span>` : "")
    + (f && (!folder || $("#search").value.trim()) ? `<span data-raw>${esc(f.name)}</span>` : "");
}

function renderSounds() {
  const n = sounds.length;
  const list = visibleSounds();
  const searching = !!$("#search").value.trim();
  $("#bigNum").textContent = n;
  $("#bigUnit").textContent = word(n, "звук", "звука", "звуков", "sound");
  $(".lib-tools").classList.toggle("hidden", !n && !folders.length);
  renderFolders();
  if (!n) {
    $("#sounds").innerHTML = '<div class="drop-empty"><b>Здесь пока пусто</b>Перетащите сюда mp3, wav или ogg — или нажмите «Добавить звуки».</div>';
  } else if (!list.length) {
    $("#sounds").innerHTML = searching
      ? '<div class="drop-empty"><b>Ничего не нашлось</b>Попробуйте другое слово.</div>'
      : '<div class="drop-empty"><b>В этой папке пусто</b>Перетащите сюда файлы или перенесите звук за ручку слева на название папки.</div>';
  } else {
    $("#sounds").innerHTML = '<div class="list">' + list.map((s) => `
      <div class="sound ${playingIds.has(s.id) ? "on" : ""}" data-id="${s.id}">
        ${searching ? "" : `<button class="grip" title="Перетащите, чтобы поменять порядок">${ICON.grip}</button>`}
        <button class="play" data-act="play" title="${playingIds.has(s.id) ? "Остановить" : "Проиграть"}">${playingIds.has(s.id) ? ICON.stop : ICON.play}</button>
        <span class="nm" data-raw title="${esc(s.name)}">${esc(s.name)}</span><span class="tags">${tagsOf(s)}</span>
        <label class="gain" title="${L("Громкость этого звука", "This sound's volume")}"><input type="range" min="-30" max="12" step="0.5" class="range" data-gain value="${s.gain_db || 0}"><span class="mono" data-raw>${fmtDb(s.gain_db || 0)}</span></label>
        <button class="key" data-act="key"></button>
        <button class="icon-btn" data-act="edit" title="Настройки звука">${ICON.edit}</button>
        <button class="icon-btn del" data-act="del" title="Удалить">${ICON.del}</button>
      </div>`).join("") + "</div>";
    $("#sounds").querySelectorAll(".sound").forEach((row) => {
      const s = sounds.find((x) => x.id === Number(row.dataset.id));
      paintKey(row.querySelector(".key"), s.hotkey, failed.includes(s.hotkey));
    });
  }
  paintStopKey();
  paintHero();
}

$("#search").oninput = renderSounds;
$("#search").onkeydown = (e) => { if (e.key === "Escape") { e.target.value = ""; renderSounds(); } };

function openFolder(id) {
  folder = id;
  $("#search").value = "";
  try { localStorage.setItem("folder", id); } catch {}
  renderSounds();
}

/** Ошибку показываем, список перечитываем в любом случае. */
async function change(cmd, args) {
  try { return await invoke(cmd, args); } catch (e) { toast(t(String(e))); } finally { await loadLibrary(); }
}

$("#folders").onclick = async (e) => {
  const b = e.target.closest("button");
  if (!b) return;
  const cur = folders.find((f) => f.id === folder);
  if ("folder" in b.dataset) return openFolder(Number(b.dataset.folder));
  if ("new" in b.dataset) {
    const name = await ask("Новая папка", "", "Создать", false, "Отмена", "");
    if (name === null) return;
    const id = await change("name_folder", { id: 0, name });
    if (id) openFolder(id);
  } else if ("rename" in b.dataset) {
    const name = await ask("Название папки", "", "Сохранить", false, "Отмена", cur.name);
    if (name !== null && name.trim() !== cur.name) change("name_folder", { id: cur.id, name });
  } else if ("remove" in b.dataset) {
    if (await ask(L(`Удалить папку «${cur.name}»?`, `Delete the “${cur.name}” folder?`), "Звуки из неё останутся в библиотеке.", "Удалить", true)) change("remove_folder", { id: cur.id });
  }
};

/* Порядок звуков. Обычное перетаскивание HTML в окне Tauri не работает (его забирает приём файлов),
   поэтому следим за указателем сами. */
$("#sounds").addEventListener("pointerdown", (e) => {
  const grip = e.target.closest(".grip");
  if (!grip || e.button !== 0) return;
  e.preventDefault();
  grip.focus();
  const row = grip.closest(".sound");
  const id = Number(row.dataset.id);
  const box = $(".content");
  let y = e.clientY, x = e.clientX, target = null;
  const clear = () => document.querySelectorAll(".sound.before, .sound.after, .chip.drop").forEach((el) => el.classList.remove("before", "after", "drop"));
  const aim = () => {
    clear();
    target = null;
    const el = document.elementFromPoint(x, y);
    const chip = el && el.closest("[data-folder]");
    if (chip) {
      chip.classList.add("drop");
      target = { folder: Number(chip.dataset.folder) };
      return;
    }
    const over = el && el.closest(".sound");
    if (!over || over === row) return;
    const r = over.getBoundingClientRect();
    const after = y > r.top + r.height / 2;
    over.classList.add(after ? "after" : "before");
    target = { sound: Number(over.dataset.id), after };
  };
  // У края списка прокручиваем его, даже если указатель стоит на месте.
  const scroll = setInterval(() => {
    const r = box.getBoundingClientRect();
    const d = y < r.top + 50 ? -10 : y > r.bottom - 50 ? 10 : 0;
    if (d) { box.scrollTop += d; aim(); }
  }, 16);
  const move = (ev) => { x = ev.clientX; y = ev.clientY; aim(); };
  const end = (ok) => {
    clearInterval(scroll);
    clear();
    row.classList.remove("dragging");
    document.body.classList.remove("drag-sound");
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", stop);
    window.removeEventListener("blur", stop);
    window.removeEventListener("keydown", esc_);
    if (!ok || !target) return;
    if ("folder" in target) change("set_sound_folder", { id, folder: target.folder });
    else change("move_sound", { id, target: target.sound, after: target.after });
  };
  const up = () => end(true), stop = () => end(false), esc_ = (ev) => { if (ev.key === "Escape") end(false); };
  row.classList.add("dragging");
  document.body.classList.add("drag-sound");
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", stop);
  window.addEventListener("blur", stop);
  window.addEventListener("keydown", esc_);
});
// То же с клавиатуры: стрелки вверх и вниз на ручке.
$("#sounds").addEventListener("keydown", async (e) => {
  if (!e.target.closest(".grip") || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
  e.preventDefault();
  const id = Number(e.target.closest(".sound").dataset.id);
  const list = visibleSounds(), down = e.key === "ArrowDown";
  const next = list[list.findIndex((s) => s.id === id) + (down ? 1 : -1)];
  if (!next) return;
  await change("move_sound", { id, target: next.id, after: down });
  $(`.sound[data-id="${id}"] .grip`)?.focus();
});

// Громкость отдельного звука: подпись — пока тянут, сохранение — когда отпустили.
$("#sounds").addEventListener("input", (e) => {
  if (e.target.matches("[data-gain]")) e.target.nextElementSibling.textContent = fmtDb(Number(e.target.value));
});
$("#sounds").addEventListener("change", (e) => {
  if (!e.target.matches("[data-gain]")) return;
  const id = Number(e.target.closest(".sound").dataset.id);
  const db = Number(e.target.value);
  const s = sounds.find((x) => x.id === id);
  if (s) s.gain_db = db;
  invoke("set_sound_gain", { id, db }).catch((err) => toast(String(err)));
});

$("#sounds").addEventListener("click", async (e) => {
  const b = e.target.closest("[data-act]");
  if (!b) return;
  const id = Number(b.closest(".sound").dataset.id);
  const s = sounds.find((x) => x.id === id);
  switch (b.dataset.act) {
    case "play":
      invoke(playingIds.has(id) ? "stop" : "play", { id });
      break;
    case "key": {
      const k = await recordKey(b);
      if (k !== null && k !== s.hotkey) {
        await invoke("set_hotkey", { id, hotkey: k }).catch((err) => toast(t(String(err))));
      }
      // Записывая сочетание, мы снимали все клавиши — возвращаем их.
      await invoke("hotkeys_resume").catch(() => {});
      await loadLibrary();
      break;
    }
    case "edit":
      editSound(s);
      break;
    case "del":
      if (!(await ask(L(`Удалить «${s.name}»?`, `Delete “${s.name}”?`), L("Звук удалится из библиотеки. Исходный файл, откуда вы его добавили, останется.", "The sound is removed from the library. The original file you added it from stays."), "Удалить", true))) return;
      await invoke("remove_sound", { id }).catch((err) => toast(String(err)));
      loadLibrary();
      break;
  }
});

/* ---------- Настройки одного звука ---------- */
// 83 450 мс → 1:23,4
function fmtTime(ms) {
  const d = Math.floor(ms / 100);
  return `${Math.floor(d / 600)}:${String(Math.floor(d / 10) % 60).padStart(2, "0")}${L(",", ".")}${d % 10}`;
}

let editing = null; // { id, ms } — ms = 0, пока длина не известна
async function editSound(s) {
  editing = { id: s.id, ms: 0 };
  $("#sName").value = s.name;
  $("#sFolder").innerHTML = `<option value="0">${L("Без папки", "No folder")}</option>` + folders.map((f) => `<option value="${f.id}">${esc(f.name)}</option>`).join("");
  $("#sFolder").value = s.folder;
  $("#sRepeat").checked = s.repeat;
  $("#sHold").checked = s.hold;
  $("#sWave svg").innerHTML = "";
  $("#sTimes").textContent = "…";
  ["#sStart", "#sEnd", "#sPlay", "#sWhole"].forEach((q) => ($(q).disabled = true));
  $("#soundModal").classList.remove("hidden");
  $("#sName").focus();
  const mine = editing;
  try {
    const w = await invoke("sound_wave", { id: s.id });
    if (editing !== mine) return; // окно уже закрыли
    mine.ms = w.ms;
    $("#sWave svg").setAttribute("viewBox", `0 0 ${w.peaks.length} 100`);
    $("#sWave svg").innerHTML = w.peaks.map((p, i) => { const h = Math.max(3, p * 0.9); return `<rect x="${i + 0.15}" width="0.7" y="${50 - h / 2}" height="${h}"/>`; }).join("");
    // Конец округляем вверх, чтобы правый край был ровно концом файла.
    const max = Math.ceil(w.ms / 10) * 10;
    $("#sStart").max = $("#sEnd").max = max;
    $("#sStart").value = s.start_ms;
    $("#sEnd").value = s.end_ms || max;
    ["#sStart", "#sEnd", "#sPlay", "#sWhole"].forEach((q) => ($(q).disabled = false));
    paintTrim();
  } catch (e) {
    if (editing === mine) $("#sTimes").textContent = t(String(e));
  }
}

function trimValue() {
  const start = Number($("#sStart").value), end = Number($("#sEnd").value);
  return { start_ms: start, end_ms: end >= editing.ms ? 0 : end };
}
function paintTrim() {
  const { start_ms, end_ms } = trimValue(), end = end_ms || editing.ms;
  $("#sTimes").textContent = `${fmtTime(start_ms)} – ${fmtTime(end)}  (${fmtTime(end - start_ms)})`;
  const bars = $("#sWave svg").children, n = bars.length;
  for (let i = 0; i < n; i++) {
    const at = ((i + 0.5) / n) * editing.ms;
    bars[i].classList.toggle("in", at >= start_ms && at <= end);
  }
}
function paintPreview() {
  $("#sPlay").textContent = t(editing && playingIds.has(editing.id) ? "Остановить" : "Послушать");
}
// Края не сходятся ближе 100 мс.
$("#sStart").oninput = (e) => { e.target.value = Math.max(0, Math.min(Number(e.target.value), Number($("#sEnd").value) - 100)); paintTrim(); };
$("#sEnd").oninput = (e) => { e.target.value = Math.max(Number(e.target.value), Number($("#sStart").value) + 100); paintTrim(); };
$("#sWhole").onclick = () => { $("#sStart").value = 0; $("#sEnd").value = $("#sEnd").max; paintTrim(); };
$("#sPlay").onclick = () => {
  const id = editing.id;
  if (playingIds.has(id)) return invoke("stop", { id });
  const v = trimValue();
  invoke("preview", { id, startMs: v.start_ms, endMs: v.end_ms, repeat: $("#sRepeat").checked });
};
function closeEdit() {
  if (editing && playingIds.has(editing.id)) invoke("stop", { id: editing.id });
  editing = null;
  $("#soundModal").classList.add("hidden");
}
$("#sCancel").onclick = closeEdit;
$("#soundModal").onkeydown = (e) => { if (e.key === "Escape") closeEdit(); if (e.key === "Enter" && e.target === $("#sName")) $("#sSave").click(); };
$("#sSave").onclick = async () => {
  const s = sounds.find((x) => x.id === editing.id);
  // Длину прочитать не удалось — обрезку не трогаем.
  const trim = editing.ms ? trimValue() : { start_ms: s.start_ms, end_ms: s.end_ms };
  const edit = { name: $("#sName").value, folder: Number($("#sFolder").value), ...trim, repeat: $("#sRepeat").checked, hold: $("#sHold").checked };
  try {
    await invoke("edit_sound", { id: editing.id, edit });
    closeEdit();
  } catch (e) { toast(t(String(e))); }
  loadLibrary();
};

/* ---------- Добавление, экспорт и импорт ---------- */
function report(r) {
  if (r.added) toast(L(`Добавлено: ${r.added}`, `Added: ${r.added}`));
  if (r.skipped.length) {
    const list = r.skipped.slice(0, 6).map(([f, why]) => `${f} — ${t(why)}`).join("\n");
    info(L("Не все файлы добавлены", "Some files were not added"), list + (r.skipped.length > 6 ? "\n…" : ""));
  }
  loadLibrary();
}

$("#btnAdd").onclick = async () => {
  try { report(await invoke("pick_sounds", { folder })); } catch (e) { toast(String(e)); }
};
$("#libExport").onclick = async (e) => {
  e.target.disabled = true;
  try {
    const n = await invoke("export_library");
    if (n !== null) toast(L(`Сохранено звуков: ${n}`, `Sounds saved: ${n}`));
  } catch (err) { toast(L("Не удалось сохранить: ", "Could not save: ") + t(String(err))); }
  e.target.disabled = false;
};
async function importLibrary(path = null) {
  $("#libImport").disabled = true;
  try {
    const r = await invoke("import_library", { path });
    if (r) {
      const lines = [L(`Добавлено звуков: ${r.added}`, `Sounds added: ${r.added}`)];
      if (r.same) lines.push(L(`Уже были в библиотеке: ${r.same}`, `Already in the library: ${r.same}`));
      if (r.keys_lost) lines.push(L(`Без клавиши, потому что она занята: ${r.keys_lost}`, `Left without a hotkey because it is taken: ${r.keys_lost}`));
      if (r.skipped.length) lines.push("", L("Не добавлены:", "Not added:"), ...r.skipped.slice(0, 6).map(([f, why]) => `${f} — ${t(why)}`), ...(r.skipped.length > 6 ? ["…"] : []));
      info(L("Библиотека загружена", "Library loaded"), lines.join("\n"));
    }
  } catch (err) { toast(t(String(err))); }
  $("#libImport").disabled = false;
  loadLibrary();
}
$("#libImport").onclick = () => importLibrary();
$("#btnStopAll").onclick = () => invoke("stop_all");

// Перетаскивание файлов: Tauri отдаёт полные пути.
if (T && T.webview) {
  T.webview.getCurrentWebview().onDragDropEvent(async (e) => {
    const p = e.payload;
    $("#dropOver").classList.toggle("hidden", !(p.type === "enter" || p.type === "over"));
    if (p.type === "drop" && p.paths && p.paths.length) {
      show("sounds");
      const zip = p.paths.find((x) => /\.zip$/i.test(x));
      if (zip) return importLibrary(zip);
      try { report(await invoke("add_sounds", { paths: p.paths, folder })); } catch (err) { toast(t(String(err))); }
    }
  });
}

listen("playing", (e) => {
  playingIds = new Set(e.payload);
  document.querySelectorAll(".sound").forEach((row) => {
    const on = playingIds.has(Number(row.dataset.id));
    if (row.classList.contains("on") === on) return;
    row.classList.toggle("on", on);
    const b = row.querySelector(".play");
    b.innerHTML = on ? ICON.stop : ICON.play;
    b.title = t(on ? "Остановить" : "Проиграть");
  });
  paintPreview();
  paintHero();
});
listen("play-error", (e) => {
  const [id, msg] = e.payload;
  const s = sounds.find((x) => x.id === id);
  toast((s ? s.name + ": " : "") + t(msg));
});
listen("audio-status", (e) => { status = e.payload; paintStatus(); });

function paintHero() {
  const live = playingIds.size > 0;
  $("#heroBar").classList.toggle("live", live);
  $("#heroLabel").textContent = live ? L(`ИГРАЕТ: ${playingIds.size}`, `PLAYING: ${playingIds.size}`) : "БИБЛИОТЕКА";
}

function paintStatus() {
  const s = status;
  let sub;
  if (!s.cable) sub = "VB-CABLE не установлен — звуки слышите только вы.";
  else if (!settings.mic_passthrough) sub = "Микрофон «CABLE Output» готов. Голос в него не идёт — это можно включить на вкладке «Микрофон».";
  else if (s.voice_live) sub = "Микрофон «CABLE Output» готов — выберите его в Discord. Ваш голос идёт вместе со звуками.";
  else sub = "Микрофон «CABLE Output» готов, но ваш настоящий микрофон не открылся — проверьте вкладку «Микрофон».";
  $("#heroSub").innerHTML = `<span class="status-dot ${s.cable && (s.voice_live || !settings.mic_passthrough) ? "ok" : "warn"}"></span>${esc(t(sub))}`;
  $("#cableCard").classList.toggle("hidden", s.cable);

  $("#cableDot").className = "status-dot " + (s.cable ? "ok" : "warn");
  $("#cableTitle").textContent = t(s.cable ? "VB-CABLE установлен" : "VB-CABLE не найден");
  $("#cableText").textContent = t(s.cable
    ? "Выберите «CABLE Output» микрофоном в Discord — инструкция ниже."
    : "Скачаем официальный установщик с vb-audio.com, проверим подпись и запустим. Windows попросит права администратора, в окне VB-Audio нажмите «Install Driver».");
  if (!cableBusy) {
    $("#cableInstall").classList.toggle("hidden", s.cable);
    $("#cableRecheck").classList.toggle("hidden", s.cable || !cableTried);
  }
  $("#voiceState").textContent = settings.mic_passthrough
    ? (s.voice_live ? L(`Голос идёт: ${s.mic}`, `Voice is on: ${s.mic}`) : s.cable ? L("Микрофон не открылся", "The microphone didn't open") + (s.error ? ": " + s.error : "") : L("Заработает, когда будет установлен VB-CABLE.", "Works once VB-CABLE is installed."))
    : t("Вас слышно в Discord и между звуками, и во время них. Выключите, если в CABLE должны идти только звуки.");
  fillDeviceNames();
}

/* ---------- Громкость ---------- */
let volTimer;
document.querySelectorAll("[data-vol]").forEach((r) => {
  r.oninput = () => {
    settings[r.dataset.vol] = Number(r.value);
    paintVolumes();
    invoke("set_volume", { selfDb: settings.self_db, micDb: settings.mic_db, voiceDb: settings.voice_db });
    clearTimeout(volTimer);
    volTimer = setTimeout(() => saveSoon(0), 300);
  };
});
function paintVolumes() {
  document.querySelectorAll("[data-vol]").forEach((r) => (r.value = settings[r.dataset.vol]));
  document.querySelectorAll("[data-vol-val]").forEach((s) => (s.textContent = fmtDb(settings[s.dataset.volVal])));
}
// −4,5 дБ / +3 дБ / 0 дБ
function fmtDb(v) {
  const n = Math.abs(v).toString().replace(".", L(",", "."));
  return (v > 0 ? "+" : v < 0 ? "−" : "") + n + L(" дБ", " dB");
}

/* ---------- Микрофон и VB-CABLE ---------- */
/** Опрашиваем уровень, только пока его видно. */
let levelTimer, levelShown = -60;
async function pollLevel() {
  clearTimeout(levelTimer);
  if (!$("#page-mic").classList.contains("active")) return;
  if (!document.hidden) {
    const v = await invoke("mic_level").catch(() => null);
    const live = v !== null && v !== undefined;
    const db = live && v > 0 ? Math.max(-60, 20 * Math.log10(v)) : -60;
    // Вверх — сразу, вниз — плавно: так полоску удобно читать.
    levelShown = live ? Math.max(db, levelShown - 3) : -60;
    $("#meter i").style.width = ((levelShown + 60) / 60) * 100 + "%";
    $("#meter").classList.toggle("hot", levelShown > -6 && levelShown <= -0.5);
    $("#meter").classList.toggle("clip", levelShown > -0.5);
    $("#levelVal").textContent = live && levelShown > -60 ? fmtDb(Math.min(0, Math.round(levelShown))) : "—";
    const hint = t(!live ? "Заработает, когда голос пойдёт в «CABLE Output»."
      : levelShown > -0.5 ? "Слишком громко: убавьте громкость голоса." : "Скажите что-нибудь: в речи полоска должна доходить примерно до трёх четвертей.");
    if ($("#levelHint").textContent !== hint) $("#levelHint").textContent = hint;
  }
  clearTimeout(levelTimer);
  levelTimer = setTimeout(pollLevel, 80);
}

let devs = { outputs: [], inputs: [] };
let cableBusy = false, cableTried = false;

async function loadDevices() {
  try { devs = await invoke("devices"); } catch { return; }
  const opts = (list, cur) => {
    const all = cur && !list.includes(cur) ? [...list, cur] : list;
    return `<option value="">${esc(L("Как в Windows", "Same as Windows"))}</option>` + all.map((n) => `<option value="${esc(n)}">${esc(n)}</option>`).join("");
  };
  $("#selOut").innerHTML = opts(devs.outputs, settings.out_device);
  $("#selMic").innerHTML = opts(devs.inputs, settings.mic_device);
  $("#selOut").value = settings.out_device;
  $("#selMic").value = settings.mic_device;
  fillDeviceNames();
}
/** В пункте «Как в Windows» показываем, что это за устройство на самом деле. */
function fillDeviceNames() {
  const o = $("#selOut").options[0], m = $("#selMic").options[0];
  if (o) o.textContent = L("Как в Windows", "Same as Windows") + (status.out && !settings.out_device ? ` (${status.out})` : "");
  if (m) m.textContent = L("Как в Windows", "Same as Windows") + (status.mic && !settings.mic_device ? ` (${status.mic})` : "");
}

const CABLE_STEPS = {
  download: "Скачиваем VB-CABLE с vb-audio.com…",
  verify: "Проверяем цифровую подпись VB-Audio…",
  setup: "Подтвердите запуск в окне Windows и нажмите «Install Driver» в установщике VB-Audio…",
};
listen("cable-progress", (e) => ($("#cableStep").textContent = t(CABLE_STEPS[e.payload] || e.payload)));

$("#cableInstall").onclick = async () => {
  const ok = await ask(
    "Установить VB-CABLE?",
    "VB-CABLE — бесплатный виртуальный кабель от VB-Audio Software (donationware). Программа скачает официальный пакет с vb-audio.com, проверит подпись и запустит их установщик.\n\nWindows попросит права администратора. В окне VB-Audio нажмите «Install Driver». После установки может понадобиться перезагрузка.",
    "Скачать и установить", false, "Отмена");
  if (!ok) return;
  cableBusy = true;
  cableTried = true;
  $("#cableInstall").classList.add("hidden");
  $("#cableRecheck").classList.add("hidden");
  $("#cableProgress").classList.remove("hidden");
  try {
    await invoke("cable_install");
    await waitCable();
  } catch (e) {
    toast(String(e));
  } finally {
    cableBusy = false;
    $("#cableProgress").classList.add("hidden");
    paintStatus();
  }
};

/** Драйвер появляется в системе не сразу — ждём несколько секунд. */
async function waitCable() {
  $("#cableStep").textContent = t("Ищем новое устройство…");
  for (let i = 0; i < 8 && !status.cable; i++) {
    await new Promise((r) => setTimeout(r, 1500));
    status = await invoke("audio_status");
  }
  paintStatus();
  if (status.cable) {
    loadDevices();
    info("VB-CABLE установлен", "Теперь в Discord: Настройки → «Голос и видео» → Устройство ввода: «CABLE Output (VB-Audio Virtual Cable)».");
  } else {
    info("Почти готово", "Установщик VB-Audio закрылся, но устройство ещё не появилось. Если вы нажали «Install Driver» — перезагрузите компьютер, после этого всё заработает.");
  }
}
$("#cableRecheck").onclick = async () => {
  await invoke("rescan_audio").catch(() => {});
  await new Promise((r) => setTimeout(r, 600));
  status = await invoke("audio_status");
  paintStatus();
  toast(t(status.cable ? "VB-CABLE установлен" : "VB-CABLE не найден"));
};

/* ---------- Настройки и внешний вид (как в Proryv) ---------- */
let settings = null;
const ACCENTS = ["#ffffff", "#7cc4e4", "#9fb4a3", "#a78bfa", "#f472b6", "#fb923c", "#facc15", "#4ade80", "#60a5fa"];
let lastBackdrop = null;

function contrastText(hex) {
  const n = parseInt(hex.slice(1), 16), r = n >> 16, g = (n >> 8) & 255, b = n & 255;
  return (r * 299 + g * 587 + b * 114) / 1000 > 140 ? "#111111" : "#ffffff";
}

function applyLook() {
  const s = settings;
  const body = document.body;
  // Белый акцент на светлой теме не виден — подменяем на почти чёрный.
  const acc = s.theme === "light" && s.accent.toLowerCase() === "#ffffff" ? "#1b1b1b" : s.accent;
  document.documentElement.style.setProperty("--accent", acc);
  document.documentElement.style.setProperty("--accent-fg", contrastText(acc));
  body.classList.toggle("no-anim", !s.animations);
  body.classList.remove("theme-light", "theme-black", "backdrop-mica", "backdrop-acrylic", "sim-backdrop");
  if (s.theme !== "dark") body.classList.add("theme-" + s.theme);
  if (s.backdrop !== "none") {
    body.classList.add("backdrop-" + s.backdrop);
    if (!T) body.classList.add("sim-backdrop");
  }
  if (T && s.backdrop !== lastBackdrop) invoke("set_backdrop", { backdrop: s.backdrop }).catch(() => {});
  lastBackdrop = s.backdrop;
  body.classList.toggle("has-bg", !!s.bg_image);
  body.style.setProperty("--bg-image", s.bg_image ? `url("${s.bg_image}")` : "none");
  body.style.setProperty("--bg-dim", String(s.bg_dim / 100));
  $("#bgDimRow").classList.toggle("hidden", !s.bg_image);
  $("#bgClear").classList.toggle("hidden", !s.bg_image);
  $("#bgDimVal").textContent = s.bg_dim + "%";
  document.querySelectorAll("#swatches button").forEach((b) => b.classList.toggle("sel", b.dataset.color === s.accent));
}

function syncControls() {
  document.querySelectorAll("[data-setting]").forEach((el) => {
    const v = settings[el.dataset.setting];
    if (el.type === "checkbox") el.checked = !!v;
    else el.value = v;
  });
  paintVolumes();
  paintStopKey();
  applyLook();
}

/** Язык применяется перезагрузкой окна — проще и без остатков старого текста. */
async function switchLang() {
  try { localStorage.setItem("lang", settings.language); } catch {}
  await flushSave();
  location.reload();
}

let saveTimer, saving = Promise.resolve();
function saveSoon(delay = 400) {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(flushSave, delay);
}
function flushSave() {
  if (!settings) return;
  clearTimeout(saveTimer);
  // По очереди: иначе старая запись может обогнать новую.
  saving = saving.then(() => invoke("save_settings", { settings })).catch((e) => toast(L("Не удалось сохранить: ", "Could not save: ") + t(String(e))));
  return saving;
}
function setSetting(key, value) {
  settings[key] = value;
  if (key === "language") return switchLang();
  syncControls();
  if (key === "mic_passthrough") paintStatus();
  saveSoon(key === "out_device" || key === "mic_device" || key === "mic_passthrough" ? 0 : 400);
}

document.addEventListener("change", (e) => {
  const el = e.target;
  if (!el.dataset || !el.dataset.setting) return;
  const v = el.type === "checkbox" ? el.checked : el.type === "range" || "num" in el.dataset ? Number(el.value) : el.value;
  setSetting(el.dataset.setting, v);
});
document.addEventListener("input", (e) => {
  if (e.target.type === "range" && e.target.dataset.setting) setSetting(e.target.dataset.setting, Number(e.target.value));
});

$("#swatches").innerHTML = ACCENTS.map((c) => `<button data-color="${c}" style="background:${c}" title="${c}"></button>`).join("");
$("#swatches").onclick = (e) => e.target.dataset.color && setSetting("accent", e.target.dataset.color);

$("#bgPick").onclick = () => $("#bgFile").click();
$("#bgClear").onclick = () => setSetting("bg_image", "");
$("#bgFile").onchange = (e) => {
  const f = e.target.files[0];
  if (!f) return;
  const url = URL.createObjectURL(f);
  const img = new Image();
  img.onload = () => {
    // Ужимаем до 1920 px, чтобы настройки не раздувались.
    const k = Math.min(1, 1920 / Math.max(img.width, img.height));
    const c = document.createElement("canvas");
    c.width = Math.round(img.width * k);
    c.height = Math.round(img.height * k);
    c.getContext("2d").drawImage(img, 0, 0, c.width, c.height);
    URL.revokeObjectURL(url);
    setSetting("bg_image", c.toDataURL("image/jpeg", 0.82));
  };
  img.onerror = () => toast(t("Не удалось открыть картинку"));
  img.src = url;
  e.target.value = "";
};

function paintStopKey() {
  if (settings && !$("#stopKey").classList.contains("rec")) paintKey($("#stopKey"), settings.stop_hotkey, failed.includes(settings.stop_hotkey));
}
$("#stopKey").onclick = async () => {
  const k = await recordKey($("#stopKey"));
  if (k === null || k === settings.stop_hotkey) {
    await invoke("hotkeys_resume").catch(() => {});
    return paintStopKey();
  }
  const old = settings.stop_hotkey;
  settings.stop_hotkey = k;
  try {
    await invoke("save_settings", { settings });
  } catch (e) {
    settings.stop_hotkey = old;
    toast(t(String(e)));
  }
  await invoke("hotkeys_resume").catch(() => {});
  loadLibrary();
};

$("#autostart").onchange = (e) => invoke("autostart_set", { on: e.target.checked }).catch((err) => { toast(String(err)); e.target.checked = !e.target.checked; });

$("#resetAll").onclick = async () => {
  if (!(await ask("Сбросить настройки?", "Громкость, устройства, тема и цвет вернутся к стандартным. Звуки и их клавиши останутся.", "Сбросить", true))) return;
  settings = { ...(await invoke("default_settings")), language: settings.language, check_updates: settings.check_updates };
  syncControls();
  await flushSave();
  loadDevices();
  loadLibrary();
  toast(t("Настройки сброшены"));
};

const openLink = (kind) => (T ? invoke("open_link", { kind }).catch((e) => toast(String(e))) : toast(kind));
document.querySelectorAll("[data-discord]").forEach((b) => (b.onclick = () => openLink("discord")));
document.querySelectorAll("[data-link]").forEach((b) => (b.onclick = () => openLink(b.dataset.link)));

/* ---------- Обновления ---------- */
let update = null;
const fmtMB = (b) => (b / 1048576).toLocaleString(LOC, { maximumFractionDigits: 1 }) + L(" МБ", " MB");
function showUpdate(text) {
  $("#upText").textContent = t(text);
  $("#upBtn").textContent = t(update ? "Обновить" : "Проверить");
  $("#navUpdate").classList.toggle("hidden", !update);
  if (update) $("#navUpdateText").textContent = L("Версия ", "Version ") + update.version;
}
async function checkUpdate(quiet) {
  if (!quiet) showUpdate("Проверяем…");
  try {
    update = await invoke("update_check");
    if (update || !quiet) showUpdate(update ? L(`Доступна версия ${update.version} (${fmtMB(update.size)})`, `Version ${update.version} is available (${fmtMB(update.size)})`) : "Установлена последняя версия");
  } catch (e) {
    if (!quiet) showUpdate(String(e));
  }
}
async function installUpdate() {
  const ok = await ask(L(`Обновить до ${update.version}?`, `Update to ${update.version}?`), L("Программа скачает установщик с GitHub, проверит его и перезапустится. Звуки, клавиши и настройки сохранятся.", "The app will download the installer from GitHub, verify it and restart. Sounds, hotkeys and settings are kept."), "Обновить", false, "Позже");
  if (!ok) return;
  $("#upBtn").disabled = true;
  showUpdate("Скачиваем…");
  try {
    await invoke("update_install");
  } catch (e) {
    showUpdate(String(e));
    toast(t(String(e)));
  } finally {
    $("#upBtn").disabled = false;
  }
}
$("#upBtn").onclick = () => (update ? installUpdate() : checkUpdate(false));
$("#navUpdate").onclick = () => { show("about"); installUpdate(); };

async function startUpdates() {
  if (settings.check_updates === "ask") {
    const yes = await ask("Проверять обновления?", "При запуске Proryv Soundpad будет спрашивать у GitHub номер последней версии. Больше ничего не отправляется. Ставится обновление только по вашему нажатию.", "Проверять", false, "Нет");
    setSetting("check_updates", yes ? "on" : "off");
  }
  if (settings.check_updates === "on") checkUpdate(true);
}

(async function init() {
  settings = await invoke("get_settings");
  if (settings.language !== savedLang) {
    try { localStorage.setItem("lang", settings.language); } catch {}
    if (resolveLang(settings.language) !== LANG && localStorage.getItem("lang") === settings.language) return location.reload();
  }
  syncControls();
  $("#autostart").checked = await invoke("autostart_get");
  status = await invoke("audio_status");
  playingIds = new Set(await invoke("playing"));
  await loadLibrary();
  paintStatus();
  loadDevices();
  // Окно создаётся заново при каждом открытии из трея — про обновления спрашиваем один раз за запуск программы.
  if (!sessionStorage.getItem("updates")) {
    sessionStorage.setItem("updates", "1");
    startUpdates();
  }
})();

/* ---------- Заглушка для просмотра в обычном браузере ---------- */
function mockInvoke(cmd, args) {
  const emit = (n, payload) => (MOCK_L[n] || []).forEach((f) => f({ payload }));
  const DEF = { out_device: "", mic_device: "", self_db: -6, mic_db: 0, voice_db: 0, mic_passthrough: true, stop_hotkey: "Ctrl+Alt+Backspace", close_to_tray: true, check_updates: "off", language: savedLang, theme: "dark", accent: "#ffffff", backdrop: "none", bg_image: "", bg_dim: 60, animations: true };
  const m = (mockInvoke.s ||= {
    settings: structuredClone(DEF),
    folders: [{ id: 101, name: L("Мемы", "Memes") }, { id: 102, name: L("Для игр", "Games") }, { id: 103, name: L("Музыка", "Music") }],
    sounds: [
      [L("Бадум-тсс", "Ba dum tss"), "Ctrl+Alt+Digit1", 101], [L("Сирена", "Siren"), "Ctrl+Alt+Digit2", 102, { hold: true, repeat: true }], [L("Аплодисменты", "Applause"), "Numpad5", 101, { start_ms: 400, end_ms: 3200 }],
      [L("Ой, всё", "Oh no"), "", 101], ["Wasted", "Ctrl+Shift+KeyW", 102, { gain_db: -4.5 }], [L("Фон для лобби", "Lobby loop"), "F8", 103, { repeat: true, gain_db: -12 }], [L("Ёлочный перезвон", "Jingle bells"), "", 0],
    ].map(([name, hotkey, folder, more], i) => ({ id: i + 1, name, file: i + ".mp3", hotkey, gain_db: 0, folder, start_ms: 0, end_ms: 0, repeat: false, hold: false, ...more })),
    playing: new Set(),
    cable: location.hash !== "#nocable",
  });
  const R = (v) => Promise.resolve(v);
  switch (cmd) {
    case "get_settings": return R(structuredClone(m.settings));
    case "default_settings": return R(structuredClone(DEF));
    case "save_settings": m.settings = args.settings; return R();
    case "get_library": return R({ sounds: structuredClone(m.sounds), folders: structuredClone(m.folders), failed: [] });
    case "audio_status": return R({ cable: m.cable, out: "Наушники (USB Audio Device)", mic: "Микрофон (USB Audio Device)", voice_live: m.cable && m.settings.mic_passthrough, error: "" });
    case "devices": return R({ outputs: ["Наушники (USB Audio Device)", "Динамики (Realtek(R) Audio)"], inputs: ["Микрофон (USB Audio Device)"], cable: m.cable });
    case "playing": return R([...m.playing]);
    case "play": m.playing.add(args.id); emit("playing", [...m.playing]); setTimeout(() => { m.playing.delete(args.id); emit("playing", [...m.playing]); }, 2500); return R();
    case "stop": m.playing.delete(args.id); emit("playing", [...m.playing]); return R();
    case "stop_all": m.playing.clear(); emit("playing", []); return R();
    case "set_hotkey": m.sounds.find((s) => s.id === args.id).hotkey = args.hotkey; return R();
    case "edit_sound": if (!args.edit.name.trim()) return Promise.reject("Название не может быть пустым"); Object.assign(m.sounds.find((s) => s.id === args.id), args.edit); return R();
    case "set_sound_gain": m.sounds.find((s) => s.id === args.id).gain_db = args.db; return R();
    case "move_sound": { const s = m.sounds.splice(m.sounds.findIndex((x) => x.id === args.id), 1)[0]; m.sounds.splice(m.sounds.findIndex((x) => x.id === args.target) + args.after, 0, s); return R(); }
    case "set_sound_folder": m.sounds.find((s) => s.id === args.id).folder = args.folder; return R();
    case "name_folder": if (!args.name.trim()) return Promise.reject("Название не может быть пустым"); if (args.id) { m.folders.find((f) => f.id === args.id).name = args.name; return R(args.id); } m.folders.push({ id: Date.now(), name: args.name }); return R(m.folders.at(-1).id);
    case "remove_folder": m.folders = m.folders.filter((f) => f.id !== args.id); m.sounds.forEach((s) => { if (s.folder === args.id) s.folder = 0; }); return R();
    case "sound_wave": return R({ ms: 4215, peaks: Array.from({ length: 180 }, (_, i) => Math.round(100 * Math.exp(-((i % 60) / 28)) * (0.55 + 0.45 * Math.abs(Math.sin(i * 1.7))))) });
    case "preview": return mockInvoke("play", args);
    case "mic_level": return R(m.cable && m.settings.mic_passthrough ? 0.12 + 0.2 * Math.abs(Math.sin(Date.now() / 300)) : null);
    case "export_library": return R(m.sounds.length);
    case "import_library": return R({ added: 12, same: 3, keys_lost: 1, skipped: [["Старый звук", "Файл не найден"]] });
    case "remove_sound": m.sounds = m.sounds.filter((s) => s.id !== args.id); return R();
    case "pick_sounds": m.sounds.push({ id: Date.now(), name: "Новый звук", file: "", hotkey: "", folder: args.folder, gain_db: 0, start_ms: 0, end_ms: 0 }); return R({ added: 1, skipped: [["видео.mp4", "Поддерживаются только mp3, wav и ogg"]] });
    case "cable_install": return new Promise((r) => { ["download", "verify", "setup"].forEach((s, i) => setTimeout(() => emit("cable-progress", s), i * 900)); setTimeout(() => { m.cable = true; emit("audio-status", { cable: true, out: "", mic: "Микрофон (USB Audio Device)", voice_live: true, error: "" }); r(); }, 3000); });
    case "autostart_get": return R(false);
    case "update_check": return R(null);
    default: return R();
  }
}
