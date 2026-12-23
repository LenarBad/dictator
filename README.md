# Dictator

<img src="desktop/public/icon.png" width="88" alt="Dictator">

**Говорите — текст появляется.** Модель на компьютере. Голос никуда не уходит.

Speak — the text appears. On-device Russian STT. No cloud, no account.

**Офлайн** · **Русский** · **Без аккаунта** · **macOS 12+ · Apple Silicon** · **Windows 10+ x64** · **Android 10+ (arm64)**

<p align="center">
  <img src="docs/hero.svg" alt="Запись: волна, таймер, хоткей. Текст появляется в Заметках." width="720">
</p>

**[Скачать](https://github.com/LenarBad/dictator/releases/latest)** — Mac: `Dictator-macos-aarch64.dmg`; Windows: `Dictator-windows-x64.exe` (около 290 МБ, программа и модель вместе). Android: `Dictator-android-arm64.apk` в [релизах с тегом `android-v*`](https://github.com/LenarBad/dictator/releases).

`⌃⇧D` / `Ctrl+Shift+D` начинает запись. Сверху экрана бежит волна. Ещё раз — текст в активном поле.

Распознавание: [GigaAM-v3](https://github.com/salute-developers/GigaAM) (Sber, MIT), полностью на компьютере. Знаки препинания и заглавные буквы приходят из модели, отдельной правки текста нет. Оболочка — [Tauri 2](https://tauri.app), Python не нужен. Intel Mac, Windows ARM и Linux — позже.

В настройках «Распознавание» есть «Разделять говорящих» — выключено по умолчанию. В диалоге появятся подписи «Спикер 1» и «Спикер 2»; имена не распознаются.

## Как пользоваться

Поставьте курсор в поле и нажмите хоткей. Говорите. Нажмите ещё раз — или кликните по индикатору сверху.

| Действие | Как |
|---|---|
| Старт / стоп | `ctrl+shift+d`, пункт меню иконки или клик по индикатору |
| Настройки | Меню иконки → «Настройки…» |
| Только копировать | В настройках выключите авто-вставку |
| История фраз | В настройках включите «Помнить последние диктовки» |
| Выход | Меню иконки → «Выход» |

Иконки в Dock / на панели задач нет — Dictator в **строке меню** (Mac) или **трее** (Windows). Запись длиннее ~25 с режется на чанки. На Mac не назначайте `ctrl+space`: система забирает его на смену языка.

Настройки пишутся сразу, без кнопки «Сохранить». Раздел «Разрешения» прячется, когда доступы уже выданы.

Dictator помнит последние 20 диктовок — только в памяти, на диск ничего не пишется. В настройках включите «Помнить последние диктовки»; с «Помнить ещё и звук» сохраняются и аудио фраз короче минуты. Из списка фразу можно скопировать или прослушать. Последняя диктовка есть в меню трея всегда, даже при выключенной истории.

## Установка

### Mac

Чип **Apple** (M1–M4), **macOS 12+**. Intel пока не собираем.

1. Скачайте `Dictator-macos-aarch64.dmg` из [Releases](https://github.com/LenarBad/dictator/releases/latest)
2. Откройте DMG и перетащите `Dictator.app` в **Программы**
3. Первый запуск: правый клик → **Открыть** (ad-hoc подпись, Gatekeeper предупредит). Не жмите **Move to Trash**
4. Включите **Микрофон** и **Универсальный доступ** для `/Applications/Dictator.app`

Запускайте копию из «Программ», не из «Загрузок».

### Windows

**Windows 10 1809+ x64.** ARM64 не собираем.

1. Скачайте `Dictator-windows-x64.exe` из [Releases](https://github.com/LenarBad/dictator/releases/latest)
2. SmartScreen: **Подробнее** → **Выполнить в любом случае** (подписи Authenticode нет)
3. В **Параметрах → Конфиденциальность → Микрофон** разрешите Dictator

После установки приложение **не ходит в интернет само**. Единственное сетевое действие — проверка обновлений по кнопке (Настройки → «Обновления»): один запрос к GitHub, только номер версии. Голос и текст не уходят никуда.

### Android

**Android 10+ (API 29), только `arm64-v8a`.** APK скачивается с GitHub, в Play Store не выходит.

1. Скачайте `Dictator-android-arm64.apk` из [релизов с тегом `android-v*`](https://github.com/LenarBad/dictator/releases) и установите (разрешите неизвестные источники)
2. Пройдите мастер: включите Dictator как клавиатуру («Языки и ввод») и разрешите микрофон
3. Выберите Dictator голосовой клавиатурой в поле ввода — говорите, текст появится там, где курсор

Плитка Quick Settings — диктовка в буфер обмена («Скопировано, вставьте»). Gboard и Samsung Keyboard свой микрофон сторонним приложениям не отдают — это ограничение Android, не баг Dictator. Подробности: [docs/ANDROID.md](docs/ANDROID.md).

Подробно и FAQ: **[docs/INSTALL.md](docs/INSTALL.md)**. Сборка из исходников (Mac): **[docs/BUILD.md](docs/BUILD.md)**. Угрозы: **[SECURITY.md](SECURITY.md)**. Заметки по Windows: **[docs/WINDOWS.md](docs/WINDOWS.md)**.

## English

Offline Russian dictation: speak, and the text is pasted into the focused field. Recognition runs on-device with [GigaAM-v3](https://github.com/salute-developers/GigaAM) (MIT). **macOS 12+ on Apple Silicon and Windows 10 1809+ x64.** Settings can label turns as «Спикер 1» and «Спикер 2»; that option is off by default and does not recognize names.

Android 10+ (arm64) gets a native app: a voice keyboard that commits text into the focused field, plus a Quick Settings tile that copies to the clipboard. Sideload `Dictator-android-arm64.apk` from the `android-v*` releases; it is not on the Play Store. See [docs/ANDROID.md](docs/ANDROID.md).

Download from [Releases](https://github.com/LenarBad/dictator/releases/latest): `Dictator-macos-aarch64.dmg` or `Dictator-windows-x64.exe`. The Mac build is ad-hoc signed, so Gatekeeper will warn; on Windows, SmartScreen will warn (no Authenticode). Enable the microphone (and on Mac, Accessibility). A recording pill appears at the top of the screen while you speak.

Full install steps (Russian): [docs/INSTALL.md](docs/INSTALL.md). Threat model: [SECURITY.md](SECURITY.md). Once installed, the app never contacts the network on its own; the only exception is the manual update check (Settings → «Обновления»), a single version-only request to GitHub.

## Лицензия

[MIT](LICENSE), © 2026 [LenarBad](https://github.com/LenarBad).  
Сторонние компоненты: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
