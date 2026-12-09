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
  $("#btnClose").onclick = () => { flushSave(); w.close(); };
  T.app.getVersion().then((v) => ($("#ver").textContent = $("#aboutVer").textContent = "v" + v));
}

document.querySelectorAll(".sidebar a").forEach((a) => (a.onclick = () => show(a.dataset.page)));
document.querySelectorAll("[data-goto]").forEach((b) => (b.onclick = () => show(b.dataset.goto)));
function show(page) {
  document.querySelectorAll(".sidebar a").forEach((a) => a.classList.toggle("active", a.dataset.page === page));
  document.querySelectorAll(".page").forEach((p) => p.classList.toggle("active", p.id === "page-" + page));
  if (page === "mic") loadDevices();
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
    function finish(v) {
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
let failed = [];
let playingIds = new Set();
let status = { cable: false, out: "", mic: "", voice_live: false, error: "" };

async function loadLibrary() {
  const r = await invoke("get_library");
  sounds = r.sounds;
  failed = r.failed;
  renderSounds();
}

function renderSounds() {
  const n = sounds.length;
  $("#bigNum").textContent = n;
  $("#bigUnit").textContent = word(n, "звук", "звука", "звуков", "sound");
  if (!n) {
    $("#sounds").innerHTML = '<div class="drop-empty"><b>Здесь пока пусто</b>Перетащите сюда mp3, wav или ogg — или нажмите «Добавить звуки».</div>';
  } else {
    $("#sounds").innerHTML = '<div class="list">' + sounds.map((s) => `
      <div class="sound ${playingIds.has(s.id) ? "on" : ""}" data-id="${s.id}">
        <button class="play" data-act="play" title="${playingIds.has(s.id) ? "Остановить" : "Проиграть"}">${playingIds.has(s.id) ? ICON.stop : ICON.play}</button>
        <span class="nm" data-raw>${esc(s.name)}</span>
        <label class="gain" title="${L("Громкость этого звука", "This sound's volume")}"><input type="range" min="-30" max="12" step="0.5" class="range" data-gain value="${s.gain_db || 0}"><span class="mono" data-raw>${fmtDb(s.gain_db || 0)}</span></label>
        <button class="key" data-act="key"></button>
        <button class="icon-btn" data-act="rename" title="Переименовать">${ICON.edit}</button>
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
    case "rename": {
      const name = await ask(L("Название звука", "Sound name"), "", L("Сохранить", "Save"), false, "Отмена", s.name);
      if (name === null || name.trim() === s.name) return;
      try { await invoke("rename_sound", { id, name }); } catch (err) { toast(String(err)); }
      loadLibrary();
      break;
    }
    case "del":
      if (!(await ask(L(`Удалить «${s.name}»?`, `Delete “${s.name}”?`), L("Звук удалится из библиотеки. Исходный файл, откуда вы его добавили, останется.", "The sound is removed from the library. The original file you added it from stays."), "Удалить", true))) return;
      await invoke("remove_sound", { id }).catch((err) => toast(String(err)));
      loadLibrary();
      break;
  }
});

function report(r) {
  if (r.added) toast(L(`Добавлено: ${r.added}`, `Added: ${r.added}`));
  if (r.skipped.length) {
    const list = r.skipped.slice(0, 6).map(([f, why]) => `${f} — ${t(why)}`).join("\n");
    info(L("Не все файлы добавлены", "Some files were not added"), list + (r.skipped.length > 6 ? "\n…" : ""));
  }
  loadLibrary();
}

$("#btnAdd").onclick = async () => {
  try { report(await invoke("pick_sounds")); } catch (e) { toast(String(e)); }
};
$("#btnStopAll").onclick = () => invoke("stop_all");

// Перетаскивание файлов: Tauri отдаёт полные пути.
if (T && T.webview) {
  T.webview.getCurrentWebview().onDragDropEvent(async (e) => {
    const p = e.payload;
    $("#dropOver").classList.toggle("hidden", !(p.type === "enter" || p.type === "over"));
    if (p.type === "drop" && p.paths && p.paths.length) {
      show("sounds");
      try { report(await invoke("add_sounds", { paths: p.paths })); } catch (err) { toast(String(err)); }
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
    invoke("set_volume", { selfDb: settings.self_db, micDb: settings.mic_db });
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
  clearTimeout(saveTimer);
  await invoke("save_settings", { settings }).catch((e) => toast(String(e)));
  location.reload();
}

let saveTimer;
function saveSoon(delay = 400) {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(flushSave, delay);
}
function flushSave() {
  if (!settings) return;
  clearTimeout(saveTimer);
  return invoke("save_settings", { settings }).catch((e) => toast(L("Не удалось сохранить: ", "Could not save: ") + t(String(e))));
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
  const DEF = { out_device: "", mic_device: "", self_db: -6, mic_db: 0, mic_passthrough: true, stop_hotkey: "Ctrl+Alt+Backspace", close_to_tray: true, check_updates: "off", language: savedLang, theme: "dark", accent: "#ffffff", backdrop: "none", bg_image: "", bg_dim: 60, animations: true };
  const m = (mockInvoke.s ||= {
    settings: structuredClone(DEF),
    sounds: [["Бадум-тсс", "Ctrl+Alt+Digit1"], ["Сирена", "Ctrl+Alt+Digit2"], ["Аплодисменты", "Numpad5"], ["Ой, всё", ""], ["Wasted", "Ctrl+Shift+KeyW"]].map(([name, hotkey], i) => ({ id: i + 1, name, file: i + ".mp3", hotkey })),
    playing: new Set(),
    cable: location.hash !== "#nocable",
  });
  const R = (v) => Promise.resolve(v);
  switch (cmd) {
    case "get_settings": return R(structuredClone(m.settings));
    case "default_settings": return R(structuredClone(DEF));
    case "save_settings": m.settings = args.settings; return R();
    case "get_library": return R({ sounds: structuredClone(m.sounds), failed: [] });
    case "audio_status": return R({ cable: m.cable, out: "Наушники (USB Audio Device)", mic: "Микрофон (USB Audio Device)", voice_live: m.cable && m.settings.mic_passthrough, error: "" });
    case "devices": return R({ outputs: ["Наушники (USB Audio Device)", "Динамики (Realtek(R) Audio)"], inputs: ["Микрофон (USB Audio Device)"], cable: m.cable });
    case "playing": return R([...m.playing]);
    case "play": m.playing.add(args.id); emit("playing", [...m.playing]); setTimeout(() => { m.playing.delete(args.id); emit("playing", [...m.playing]); }, 2500); return R();
    case "stop": m.playing.delete(args.id); emit("playing", [...m.playing]); return R();
    case "stop_all": m.playing.clear(); emit("playing", []); return R();
    case "set_hotkey": m.sounds.find((s) => s.id === args.id).hotkey = args.hotkey; return R();
    case "rename_sound": m.sounds.find((s) => s.id === args.id).name = args.name; return R();
    case "remove_sound": m.sounds = m.sounds.filter((s) => s.id !== args.id); return R();
    case "pick_sounds": m.sounds.push({ id: Date.now(), name: "Новый звук", file: "", hotkey: "" }); return R({ added: 1, skipped: [["видео.mp4", "Поддерживаются только mp3, wav и ogg"]] });
    case "cable_install": return new Promise((r) => { ["download", "verify", "setup"].forEach((s, i) => setTimeout(() => emit("cable-progress", s), i * 900)); setTimeout(() => { m.cable = true; emit("audio-status", { cable: true, out: "", mic: "Микрофон (USB Audio Device)", voice_live: true, error: "" }); r(); }, 3000); });
    case "autostart_get": return R(false);
    case "update_check": return R(null);
    default: return R();
  }
}
