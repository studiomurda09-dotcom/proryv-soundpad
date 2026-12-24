# Proryv Soundpad

Звуки в микрофон по горячим клавишам — для Discord и игр. Часть линейки бесплатных утилит **Proryv**.

**Бесплатно навсегда** — без рекламы, телеметрии, подписок и «премиума». Открытый код.

*English version below.*

## Скачать

Последняя версия — на странице [Releases](../../releases/latest): файл `ProryvSoundpad-Setup-x.y.z.exe`.
Установка для текущего пользователя, права администратора не нужны. Также ставится через Proryv Launcher.

> **Windows пишет «Интеллектуальное управление приложениями заблокировало приложение»?**
> Это значит только то, что у файла пока нет цифровой подписи. Программа не вирус: весь исходный код открыт в этом репозитории, а установщик собирается автоматически на GitHub Actions.

## Что умеет

- **Библиотека звуков.** mp3, wav и ogg — кнопкой «Добавить звуки» или просто перетащите файлы в окно. Файлы копируются к себе, так что оригиналы можно удалять.
- **Порядок в библиотеке.** Поиск по названию, папки и свой порядок звуков — перетаскиванием за ручку слева.
- **Настройки каждого звука.** Обрезка начала и конца по форме волны (сам файл не меняется), повтор по кругу и режим «играет, пока держите клавишу».
- **Библиотека одним файлом.** Настройки → «Данные»: сохранить все звуки с папками, порядком, клавишами и обрезкой в zip и добавить их на другом компьютере.
- **Горячая клавиша на каждый звук.** Работает везде, даже в игре и когда окно закрыто. Повторное нажатие запускает звук заново. Есть общая клавиша «Остановить все» (по умолчанию `Ctrl + Alt + Backspace`).
- **Громкость в дБ.** «Себе» — сколько слышите вы в наушниках, «В микрофон» — сколько слышат в Discord и играх, плюс своя громкость у каждого звука: от −30 до +12 дБ, 0 дБ — как в файле. Перегруз мягко сдерживает лимитер, без хрипа.
- **Чистый звук.** Если частота файла и устройства разная (44,1 и 48 кГц), звук пересчитывается качественным sinc-ресемплером — верха не срезаются. Если совпадает — идёт отсчёт в отсчёт.
- **Ваш голос не пропадает.** Настоящий микрофон подмешивается в виртуальный, поэтому вас слышно и между звуками, и во время них. Можно выключить. Громкость голоса настраивается отдельно, рядом — индикатор уровня.
- **Работает в фоне.** Крестик сворачивает в трей, окно при этом закрывается целиком — остаются только звук и горячие клавиши. Можно запускать вместе с Windows.

## Как это устроено

Звук играет сразу в два места: в ваши наушники и во вход виртуального кабеля **VB-CABLE** («CABLE Input»). Всё, что попало в кабель, Windows показывает как микрофон **«CABLE Output»** — его и выбирают в Discord и играх.

### VB-CABLE

VB-CABLE — бесплатный виртуальный аудиокабель от [VB-Audio Software](https://vb-audio.com/Cable/) (donationware: если пользуетесь — поддержите авторов). Мы его **не распространяем** и не вшиваем в установщик.

Если кабеля нет, программа предложит поставить его на вкладке «Микрофон». По вашей кнопке она:

1. скачивает официальный пакет только с `download.vb-audio.com`;
2. проверяет цифровую подпись установщика VB-Audio — без неё ничего не запускается;
3. запускает их установщик с правами администратора (Windows спросит разрешение), а вы жмёте «Install Driver».

После установки иногда нужна перезагрузка.

### Как включить в Discord

1. Discord → Настройки → «Голос и видео».
2. Устройство ввода: **CABLE Output (VB-Audio Virtual Cable)**.
3. «Обработка голоса»: выключите шумоподавление (и Krisp), эхоподавление и автоматическую регулировку усиления — иначе Discord принимает звуки за шум и глушит их.
4. Режим ввода — «Активация по голосу» с низким порогом (снимите автоопределение чувствительности) или «Push to talk».

Звуки в наушниках тише во время звонка? Это Windows приглушает «другие звуки» на 80%: Панель управления → «Звук» → «Связь» → «Действие не требуется». В Discord — «Приглушение» на 0%.

В играх — так же: выберите «CABLE Output» микрофоном в настройках звука игры.

## Почему мало памяти

- В трее окно с интерфейсом уничтожается целиком, браузерный движок не висит в фоне.
- Наушники открываются, только пока играет звук (и пару секунд после), — Windows спокойно уходит в сон.
- Заранее в память читаются только звуки с горячими клавишами (у длинных — первые секунды), всего не больше 32 МБ. Остальное читается, пока звук уже играет.

## Сборка

Нужны [Rust](https://rustup.rs), [Node.js](https://nodejs.org) и Visual Studio Build Tools (C++).

```powershell
npm install
.\build.ps1
```

Готовый установщик появится в `dist\`. Программа — `src-tauri` + `ui`, установщик — `installer`.

Тесты: `cargo test` в `src-tauri`. Проверка на настоящих устройствах (тихий тон 0,4 с в наушники и кабель, голос с микрофона): `cargo test live_devices -- --ignored --nocapture`.

**Privacy policy:** this program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. It has no telemetry. Your sounds and voice never leave your computer. The app goes online only (1) to check for updates, after the user allows it, and (2) to download VB-CABLE from vb-audio.com when the user presses “Install”.

## Сообщество

Новости, помощь и другие утилиты Proryv — в [Discord](https://discord.gg/SzRm7GNyU9).

## Лицензия

[GPL-3.0](LICENSE). VB-CABLE — продукт VB-Audio Software и распространяется на их условиях.

---

# Proryv Soundpad (English)

Play sounds into your microphone with hotkeys — for Discord and games. Part of the free **Proryv** tool family.

**Free forever** — no ads, no telemetry, no subscriptions or “premium”. Open source.

## Download

Get `ProryvSoundpad-Setup-x.y.z.exe` from [Releases](../../releases/latest). Installs for the current user, no administrator rights needed. Also available in Proryv Launcher.

## Features

- **Sound library.** mp3, wav and ogg — use “Add sounds” or drop files into the window. Files are copied into the app, so you can delete the originals.
- **A tidy library.** Search by name, folders, and your own order — drag sounds by the handle on the left.
- **Settings for every sound.** Trim the start and end on a waveform (the file itself is not changed), repeat, and “play while the key is held”.
- **The library in one file.** Settings → “Data”: save all sounds with folders, order, hotkeys and trims to a zip and add them on another PC.
- **A hotkey for every sound.** Works everywhere, even in games and with the window closed. Pressing again restarts the sound. A global “Stop all” hotkey (`Ctrl + Alt + Backspace` by default).
- **Volume in dB.** “For me” — what you hear in your headphones; “Into the mic” — what people hear in Discord and games; plus a volume for every sound: −30 to +12 dB, 0 dB is as in the file. A soft limiter holds overload back instead of crackling.
- **Clean sound.** When the file and device rates differ (44.1 vs 48 kHz) a high-quality sinc resampler converts it — no dulled highs. When they match, samples go through untouched.
- **Your voice doesn't drop.** Your real microphone is mixed into the virtual one, so people hear you between sounds and during them. Can be turned off. Your voice has its own volume with a level meter next to it.
- **Runs in the background.** The close button hides to the tray and the window closes completely — only sound and hotkeys keep running. Can start with Windows.

## How it works

Each sound plays to two places at once: your headphones and the input of the **VB-CABLE** virtual cable (“CABLE Input”). Windows exposes everything sent into the cable as the **“CABLE Output”** microphone — pick it in Discord and games.

VB-CABLE is a free virtual audio cable by [VB-Audio Software](https://vb-audio.com/Cable/) (donationware — please support the authors if you use it). We **don't redistribute** it. If it's missing, the Microphone tab offers to install it: on your click the app downloads the official package from `download.vb-audio.com` only, checks the digital signature of the VB-Audio installer and runs it as administrator; you press “Install Driver”. A restart may be needed.

**Discord:** Settings → Voice & Video → Input device: **CABLE Output (VB-Audio Virtual Cable)**. In “Voice Processing” turn off noise suppression (and Krisp), echo cancellation and automatic gain control — otherwise Discord takes sounds for noise. Input mode: Voice Activity with a low threshold (untick automatic sensitivity) or Push to Talk.

Sounds quieter in your headphones during a call? Windows turns “other sounds” down by 80%: Control Panel → Sound → Communications → “Do nothing”. In Discord set Attenuation to 0%.

## Building

Requires [Rust](https://rustup.rs), [Node.js](https://nodejs.org) and Visual Studio Build Tools (C++).

```powershell
npm install
.\build.ps1
```

The installer lands in `dist\`.

## License

[GPL-3.0](LICENSE). VB-CABLE is a VB-Audio Software product distributed under its own terms.
