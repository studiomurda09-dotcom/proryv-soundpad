"use strict";
/* Английский перевод. Интерфейс пишется по-русски, наблюдатель переводит текст, который
   появляется на странице. Строки с числами и именами — через L(ru, en) в коде.
   Внутрь [data-raw] не лезем: там названия звуков и устройств. */

const EN = {
  // Меню и окно
  "Свернуть": "Minimize", "Закрыть": "Close", "Звуки": "Sounds", "Микрофон": "Microphone", "Настройки": "Settings", "О программе": "About",
  "Отмена": "Cancel", "Да": "Yes", "Нет": "No", "Понятно": "Got it", "Сохранить": "Save", "Удалить": "Delete",

  // Звуки
  "БИБЛИОТЕКА": "LIBRARY", "звук": "sound", "звука": "sounds", "звуков": "sounds",
  "Добавить звуки": "Add sounds", "Остановить все": "Stop all",
  "Нужен виртуальный микрофон VB-CABLE": "VB-CABLE virtual microphone is needed",
  "Без него звуки слышите только вы. Программа скачает его с сайта авторов и запустит установку.": "Without it only you hear the sounds. The app downloads it from its authors' site and starts the setup.",
  "Установить": "Install", "Громкость": "Volume", "Себе": "For me", "Сколько слышите вы в наушниках.": "How loud you hear it in your headphones.",
  "В микрофон": "Into the mic",
  "Сколько слышат в Discord и играх. 0 дБ — как в файле, выше — громче; перегруз мягко сдерживается.": "How loud others hear it in Discord and games. 0 dB is as in the file, higher is louder; overload is softly held back.",
  "Перетащите mp3, wav или ogg прямо в окно. Клавиши работают и в играх, когда окно закрыто.": "Drop mp3, wav or ogg right into the window. Hotkeys work in games too, even with the window closed.",
  "Здесь пока пусто": "Nothing here yet", "Перетащите сюда mp3, wav или ogg — или нажмите «Добавить звуки».": "Drop mp3, wav or ogg here — or press “Add sounds”.",
  "Проиграть": "Play", "Остановить": "Stop", "Переименовать": "Rename", "Название звука": "Sound name",
  "Задать клавишу": "Set hotkey", "Нажмите сочетание…": "Press keys…", "Добавьте Ctrl, Alt или Shift": "Add Ctrl, Alt or Shift",
  "Нажмите, чтобы задать. Backspace — убрать.": "Click to set. Backspace clears.",
  "Отпустите, чтобы добавить звуки": "Drop to add sounds", "Не все файлы добавлены": "Some files were not added",
  "Поддерживаются только mp3, wav и ogg": "Only mp3, wav and ogg are supported", "Файл не найден": "File not found", "Это папка, а не файл": "This is a folder, not a file",
  "Файл больше 50 МБ": "The file is larger than 50 MB", "Не удалось прочитать звук: формат не распознан": "Could not read the sound: unknown format",
  "В файле нет звука": "The file has no audio", "Этот кодек не поддерживается": "This codec is not supported", "Звук длиннее 10 минут": "The sound is longer than 10 minutes",
  "Название не может быть пустым": "The name can't be empty", "Звук не найден": "Sound not found",
  "Такое сочетание Windows не поддерживает": "Windows doesn't support this key combination",
  "Это сочетание уже занято другим звуком": "This combination is already used by another sound",
  "Это сочетание уже занято другой программой": "This combination is already taken by another program",
  "VB-CABLE не установлен — звуки слышите только вы.": "VB-CABLE is not installed — only you hear the sounds.",
  "Микрофон «CABLE Output» готов. Голос в него не идёт — это можно включить на вкладке «Микрофон».": "The “CABLE Output” mic is ready. Your voice doesn't go into it — you can turn that on in the Microphone tab.",
  "Микрофон «CABLE Output» готов — выберите его в Discord. Ваш голос идёт вместе со звуками.": "The “CABLE Output” mic is ready — pick it in Discord. Your voice goes along with the sounds.",
  "Микрофон «CABLE Output» готов, но ваш настоящий микрофон не открылся — проверьте вкладку «Микрофон».": "The “CABLE Output” mic is ready, but your real microphone didn't open — check the Microphone tab.",

  "Поиск по названию": "Search by name", "+ Папка": "+ Folder", "Новая папка": "New folder", "Создать": "Create", "Название папки": "Folder name",
  "Переименовать папку": "Rename folder", "Удалить папку": "Delete folder", "Звуки из неё останутся в библиотеке.": "Its sounds stay in the library.",
  "Папка не найдена": "Folder not found", "Папка с таким названием уже есть": "There is already a folder with this name",
  "Ничего не нашлось": "Nothing found", "Попробуйте другое слово.": "Try another word.", "В этой папке пусто": "This folder is empty",
  "Перетащите сюда файлы или перенесите звук за ручку слева на название папки.": "Drop files here, or drag a sound by the handle on its left onto the folder name.",
  "Перетащите, чтобы поменять порядок": "Drag to change the order",
  "Настройки звука": "Sound settings", "Папка": "Folder", "Обрезка": "Trim", "Весь звук": "Whole sound", "Послушать": "Listen", "Начало": "Start", "Конец": "End",
  "Потяните края. Слышно только вам, сам файл не меняется.": "Drag the edges. Only you hear it, and the file itself is not changed.",
  "Повторять по кругу": "Repeat", "Остановить — нажать клавишу ещё раз.": "Press the hotkey again to stop.",
  "Играет, пока держите клавишу": "Play while the key is held", "Отпустили — звук затих.": "Release it and the sound fades out.",
  "Это не библиотека Proryv Soundpad": "This is not a Proryv Soundpad library", "Недопустимое имя файла в архиве": "Bad file name in the archive",
  "Архив повреждён": "The archive is damaged", "Архив слишком большой": "The archive is too large",

  // Микрофон
  "Виртуальный микрофон": "Virtual microphone",
  "Звуки идут в VB-CABLE — бесплатный виртуальный кабель от VB-Audio. Discord и игры видят его как микрофон «CABLE Output», а ваш голос программа подмешивает туда же.": "Sounds go into VB-CABLE, a free virtual cable by VB-Audio. Discord and games see it as the “CABLE Output” microphone, and the app mixes your voice into it too.",
  "VB-CABLE установлен": "VB-CABLE is installed", "VB-CABLE не найден": "VB-CABLE not found",
  "Выберите «CABLE Output» микрофоном в Discord — инструкция ниже.": "Pick “CABLE Output” as your microphone in Discord — see the steps below.",
  "Скачаем официальный установщик с vb-audio.com, проверим подпись и запустим. Windows попросит права администратора, в окне VB-Audio нажмите «Install Driver».": "We'll download the official installer from vb-audio.com, check its signature and run it. Windows will ask for administrator rights; press “Install Driver” in the VB-Audio window.",
  "Установить VB-CABLE": "Install VB-CABLE", "Проверить снова": "Check again", "Устройства": "Devices",
  "Наушники": "Headphones", "Куда звуки идут, чтобы их слышали вы.": "Where sounds play so that you hear them.",
  "Ваш микрофон": "Your microphone", "Голос с него идёт в «CABLE Output» вместе со звуками.": "Your voice from it goes into “CABLE Output” along with the sounds.",
  "Пропускать голос в виртуальный микрофон": "Pass your voice into the virtual mic",
  "Вас слышно в Discord и между звуками, и во время них. Выключите, если в CABLE должны идти только звуки.": "People hear you in Discord between sounds and during them. Turn off if only sounds should go into CABLE.",
  "Громкость голоса": "Voice volume", "Насколько громко вас слышат в Discord и играх. 0 дБ — как с микрофона.": "How loud people hear you in Discord and games. 0 dB is as from the microphone.",
  "Уровень голоса": "Voice level", "Заработает, когда голос пойдёт в «CABLE Output».": "Works once your voice goes into “CABLE Output”.",
  "Слишком громко: убавьте громкость голоса.": "Too loud: turn the voice volume down.",
  "Скажите что-нибудь: в речи полоска должна доходить примерно до трёх четвертей.": "Say something: while you speak the bar should reach about three quarters.",
  "Демонстрация экрана в Discord": "Screen sharing in Discord",
  "Если голос попадает в звук демонстрации, попробуйте показать отдельное окно вместо всего экрана. Если голос всё равно слышен, остановите демонстрацию или выключите передачу её звука.": "If your voice is audible in the stream audio, try sharing a single window instead of the entire screen. If it is still audible, stop sharing or turn off audio sharing.",
  "Как включить в Discord": "How to set it up in Discord",
  "Откройте Discord → Настройки → «Голос и видео»": "Open Discord → Settings → “Voice & Video”",
  "Устройство ввода: «CABLE Output (VB-Audio Virtual Cable)»": "Input device: “CABLE Output (VB-Audio Virtual Cable)”",
  "В играх — так же: выберите «CABLE Output» микрофоном в настройках звука игры.": "Same in games: pick “CABLE Output” as the microphone in the game's audio settings.",
  "«Обработка голоса»: выключите шумоподавление, эхоподавление и автоматическую регулировку усиления": "“Voice Processing”: turn off noise suppression, echo cancellation and automatic gain control",
  "Иначе Discord принимает звуки за шум и эхо и глушит их, а автоусиление «качает» громкость. Krisp тоже выключите.": "Otherwise Discord takes sounds for noise and echo and mutes them, and automatic gain makes the volume pump. Turn Krisp off too.",
  "Режим ввода: «Активация по голосу» с низким порогом или «Push to talk»": "Input mode: “Voice Activity” with a low threshold, or “Push to Talk”",
  "Снимите «Автоматически определять чувствительность» и сдвиньте порог влево — иначе начало и тихие места звука обрежутся.": "Untick “Automatically determine input sensitivity” and move the threshold left — otherwise the start and quiet parts of a sound get cut.",
  "Звуки в наушниках тише во время звонка?": "Sounds quieter in your headphones during a call?",
  "Windows: Панель управления → «Звук» → вкладка «Связь» → «Действие не требуется»": "Windows: Control Panel → “Sound” → “Communications” tab → “Do nothing”",
  "По умолчанию Windows приглушает все звуки на 80%, пока идёт звонок. В Discord-микрофон это не попадает — только в ваши наушники.": "By default Windows turns all other sounds down by 80% during a call. This doesn't reach the Discord mic — only your headphones.",
  "Discord: «Голос и видео» → «Приглушение» — 0%": "Discord: “Voice & Video” → “Attenuation” — 0%",
  "Discord сам делает другие программы тише, когда кто-то говорит.": "Discord itself makes other apps quieter when someone speaks.",
  "Громкость этого звука": "This sound's volume",
  "Проверьте: нажмите клавишу звука во время «Проверки микрофона»": "Test it: press a sound's hotkey during “Mic Test”",
  "Полоска громкости в Discord должна прыгнуть.": "The volume bar in Discord should jump.",
  "Установить VB-CABLE?": "Install VB-CABLE?", "Скачать и установить": "Download and install",
  "VB-CABLE — бесплатный виртуальный кабель от VB-Audio Software (donationware). Программа скачает официальный пакет с vb-audio.com, проверит подпись и запустит их установщик.\n\nWindows попросит права администратора. В окне VB-Audio нажмите «Install Driver». После установки может понадобиться перезагрузка.": "VB-CABLE is a free virtual cable by VB-Audio Software (donationware). The app will download the official package from vb-audio.com, check its signature and run their installer.\n\nWindows will ask for administrator rights. Press “Install Driver” in the VB-Audio window. A restart may be needed afterwards.",
  "Скачиваем VB-CABLE с vb-audio.com…": "Downloading VB-CABLE from vb-audio.com…", "Проверяем цифровую подпись VB-Audio…": "Checking the VB-Audio digital signature…",
  "Подтвердите запуск в окне Windows и нажмите «Install Driver» в установщике VB-Audio…": "Confirm in the Windows prompt and press “Install Driver” in the VB-Audio installer…",
  "Ищем новое устройство…": "Looking for the new device…",
  "Теперь в Discord: Настройки → «Голос и видео» → Устройство ввода: «CABLE Output (VB-Audio Virtual Cable)».": "Now in Discord: Settings → “Voice & Video” → Input device: “CABLE Output (VB-Audio Virtual Cable)”.",
  "Почти готово": "Almost done",
  "Установщик VB-Audio закрылся, но устройство ещё не появилось. Если вы нажали «Install Driver» — перезагрузите компьютер, после этого всё заработает.": "The VB-Audio installer has closed, but the device hasn't appeared yet. If you pressed “Install Driver”, restart your PC and it will work.",
  "Не удалось скачать VB-CABLE с vb-audio.com": "Could not download VB-CABLE from vb-audio.com",
  "В скачанном пакете нет установщика VB-CABLE": "The downloaded package has no VB-CABLE installer",
  "Подпись установщика VB-CABLE не прошла проверку — запуск отменён": "The VB-CABLE installer signature failed the check — not started",
  "Установка отменена: Windows не получила разрешение администратора": "Installation cancelled: Windows didn't get administrator permission",

  // Настройки
  "Всё сохраняется само — кнопки «Сохранить» нет.": "Everything is saved automatically — there's no Save button.",
  "Горячие клавиши": "Hotkeys", "Остановить все звуки": "Stop all sounds", "Работает везде, даже в игре.": "Works everywhere, even in a game.",
  "Работа в фоне": "Background", "Крестик сворачивает в трей": "Close button hides to tray",
  "Окно закрывается полностью, остаются только звук и горячие клавиши — почти без расхода памяти. Выйти — через значок в трее.": "The window closes completely; only sound and hotkeys keep running — almost no memory used. Quit from the tray icon.",
  "Запускать вместе с Windows": "Start with Windows", "Сразу в трей, без окна.": "Straight to the tray, no window.",
  "Внешний вид": "Appearance", "Тема": "Theme", "Тёмная, чёрная (для OLED-экранов) или светлая.": "Dark, black (for OLED screens) or light.",
  "Тёмная": "Dark", "Чёрная": "Black", "Светлая": "Light", "Акцентный цвет": "Accent color", "Кнопки, прогресс, галочки и переключатели.": "Buttons, progress, checkmarks and switches.",
  "Картинка на фоне": "Background picture", "Своя картинка под интерфейсом. Хранится в настройках — исходный файл можно удалить.": "Your own picture behind the interface. It is stored in settings — you can delete the original file.",
  "Выбрать…": "Choose…", "Убрать": "Remove", "Затемнение картинки": "Picture dimming", "Чтобы текст хорошо читался.": "Keeps the text readable.",
  "Прозрачность окна": "Window transparency", "Сквозь окно размыто виден рабочий стол. Mica и Acrylic работают только в Windows 11.": "The desktop shows through, blurred. Mica and Acrylic work only on Windows 11.",
  "Анимации": "Animations", "Отключите для слабых ПК.": "Turn off on slow PCs.",
  "Язык": "Language", "Как в Windows": "Same as Windows", "Язык и обновления": "Language & updates",
  "Проверять обновления при запуске": "Check for updates on startup", "Программа спросит у GitHub номер последней версии. Больше ничего не отправляется.": "The app asks GitHub for the latest version number. Nothing else is sent.",
  "Сохранить библиотеку в файл": "Save the library to a file", "Все звуки с папками, порядком, клавишами и обрезкой — одним файлом. Для копии или другого компьютера.": "All sounds with folders, order, hotkeys and trims in one file. For a backup or another PC.",
  "Сохранить…": "Save…", "Добавить звуки из такого файла": "Add sounds from such a file", "Ваши звуки останутся, новые добавятся к ним. Такие же второй раз не добавятся.": "Your sounds stay and new ones are added to them. Identical sounds are not added twice.",
  "Спросить": "Ask", "Данные": "Data", "Сбросить настройки": "Reset settings", "Сбросить": "Reset", "Сбросить настройки?": "Reset settings?",
  "Громкость, устройства, тема и цвет вернутся к стандартным. Звуки и их клавиши останутся.": "Volume, devices, theme and color return to defaults. Your sounds and their hotkeys stay.",
  "Настройки сброшены": "Settings reset", "Не удалось открыть картинку": "Could not open the picture",

  // Обновления и «О программе»
  "Проверять обновления?": "Check for updates?",
  "При запуске Proryv Soundpad будет спрашивать у GitHub номер последней версии. Больше ничего не отправляется. Ставится обновление только по вашему нажатию.": "On startup Proryv Soundpad will ask GitHub for the latest version number. Nothing else is sent. Updates are installed only when you click.",
  "Проверять": "Check", "Обновления": "Updates", "Новые версии ставятся прямо из программы.": "New versions are installed right from the app.", "Проверить": "Check",
  "Проверяем…": "Checking…", "Скачиваем…": "Downloading…", "Установлена последняя версия": "You have the latest version", "Не удалось связаться с GitHub": "Could not reach GitHub",
  "Не удалось скачать обновление": "Could not download the update", "Файл обновления повреждён — установка отменена": "The update file is damaged — installation cancelled",
  "Не удалось проверить подлинность обновления": "Could not verify the update", "В новом релизе нет установщика": "The new release has no installer",
  "GitHub ответил непонятно, попробуйте позже": "Unexpected reply from GitHub, try again later", "Обновить": "Update", "Позже": "Later",
  "Звуки в микрофон по горячим клавишам — для Discord и игр. Написано на Rust.": "Sounds into your mic on hotkeys — for Discord and games. Written in Rust.",
  "Discord-сервер": "Discord server", "Новости, помощь и другие утилиты Proryv.": "News, help and other Proryv tools.", "Открыть": "Open",
  "Виртуальный кабель": "Virtual cable", "VB-CABLE © VB-Audio Software. Donationware — поддержите авторов, если пользуетесь.": "VB-CABLE © VB-Audio Software. Donationware — support the authors if you use it.", "Сайт": "Website",
  "Лицензия": "License", "Движок": "Engine", "Принципы": "Principles", "Бесплатно. Навсегда": "Free. Forever",
  "Как и все утилиты Proryv — без подписок, платных версий и «премиума».": "Like all Proryv tools — no subscriptions, paid versions or “premium”.",
  "Почти не ест память": "Barely uses memory", "В трее окно закрывается целиком. Устройства звука открываются, только когда нужны.": "In the tray the window closes completely. Audio devices are opened only when needed.",
  "Кабель — от его авторов": "The cable comes from its authors", "VB-CABLE скачивается только с vb-audio.com и только по вашей кнопке. Перед запуском проверяем цифровую подпись.": "VB-CABLE is downloaded only from vb-audio.com and only when you press the button. We check its digital signature before running it.",
  "Без рекламы и телеметрии": "No ads or telemetry", "Открытый код. Ваши звуки и голос никуда не отправляются.": "Open source. Your sounds and voice are never sent anywhere.",
};

function resolveLang(v) {
  if (v === "ru" || v === "en") return v;
  return /^(ru|be|uk|kk)/i.test(navigator.language || "ru") ? "ru" : "en";
}
// Язык известен сразу, ещё до чтения настроек; при смене окно перезагружается.
let savedLang = "system";
try { savedLang = localStorage.getItem("lang") || "system"; } catch {}
const LANG = resolveLang(savedLang);
const LOC = LANG === "en" ? "en-US" : "ru-RU";
document.documentElement.lang = LANG;

const L = (ru, en) => (LANG === "en" ? en : ru);
function t(s) {
  if (LANG !== "en") return s;
  return EN[s.trim().replace(/\s+/g, " ")] ?? s;
}

function trNode(n) {
  if (n.nodeType === 3) {
    const p = n.parentElement;
    if (!p || !/[а-яё]/i.test(n.nodeValue) || p.closest("script, style, [data-raw]")) return;
    const v = t(n.nodeValue);
    if (v !== n.nodeValue) n.nodeValue = v;
    return;
  }
  if (n.nodeType !== 1 || n.closest("[data-raw]")) return;
  for (const a of ["placeholder", "title"]) {
    const v = n.getAttribute(a);
    if (v && t(v) !== v) n.setAttribute(a, t(v));
  }
  n.childNodes.forEach(trNode);
}
if (LANG === "en") {
  trNode(document.body);
  new MutationObserver((list) => list.forEach((m) => (m.type === "characterData" ? trNode(m.target) : m.addedNodes.forEach(trNode))))
    .observe(document.body, { subtree: true, childList: true, characterData: true });
}
